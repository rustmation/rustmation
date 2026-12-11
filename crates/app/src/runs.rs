use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wormation_db::{PgPool, Uuid, queue, retention::FlowSettings, runs as store};
use wormation_engine::{FlowDefinition, NodeCatalog};
use wormation_nodes::Registry;

use crate::{Error, Result, events::RunEvents, flows};
use std::time::Duration;

pub async fn wait(
    pool: &PgPool,
    events: &RunEvents,
    tenant: Uuid,
    id: Uuid,
    seconds: u32,
) -> Result<store::RunSummary> {
    let mut notifications = events.subscribe();
    let deadline = tokio::time::sleep(Duration::from_secs(u64::from(seconds.min(30))));
    tokio::pin!(deadline);
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.tick().await;
    loop {
        let run = store::status(pool, tenant, id)
            .await?
            .ok_or(Error::NotFound("run"))?;
        if run.status.is_final() || seconds == 0 {
            return Ok(run);
        }
        loop {
            tokio::select! {
                _ = &mut deadline => return store::status(pool, tenant, id).await?.ok_or(Error::NotFound("run")),
                _ = tick.tick() => break,
                result = notifications.recv() => {
                    if result.map_or(true, |run| run == id) { break; }
                }
            }
        }
    }
}

pub struct Start<'a> {
    pub flow: Uuid,
    pub draft: Option<&'a FlowDefinition>,
    pub trace_detail: bool,
    pub trigger_node: Option<&'a str>,
    pub target_node: Option<&'a str>,
    pub reuse_run: Option<Uuid>,
    pub settings: Option<&'a FlowSettings>,
    pub input: &'a Value,
}

pub async fn start(
    pool: &PgPool,
    registry: &Registry,
    tenant: Uuid,
    input: Start<'_>,
) -> Result<Uuid> {
    let saved = flows::get(pool, tenant, input.flow).await?;
    let definition = input.draft.unwrap_or(&saved.definition.0);
    flows::validate(registry, definition)?;
    wormation_db::flows::validate_error_flow(pool, tenant, Some(input.flow), input.settings)
        .await?;
    let trigger = definition
        .select_trigger(registry, input.trigger_node)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    let path = if let Some(target) = input.target_node {
        if definition.node(target).is_none() {
            return Err(Error::NotFound("target node"));
        }
        let path = definition.path_to(target);
        if !path.contains(trigger.id.as_str()) {
            return Err(Error::Invalid(
                "select a trigger that reaches the target node".into(),
            ));
        }
        Some(path)
    } else {
        None
    };
    let start = queue::Start {
        node: Some(&trigger.id),
        settings: input.settings.or(Some(&saved.settings.0)),
        stop_node: input.target_node,
        trace_detail: input.trace_detail && input.draft.is_some(),
        version: (definition == &saved.definition.0
            && input
                .settings
                .is_none_or(|settings| settings == &saved.settings.0))
        .then_some(saved.draft_version),
        ..queue::Start::new("manual", queue::RunMode::Manual)
    };
    let Some(source_id) = input.reuse_run else {
        return queue::enqueue(
            pool,
            tenant,
            input.flow,
            start,
            input.input,
            Some(definition),
        )
        .await?
        .ok_or(Error::NotFound("flow"));
    };
    let (Some(mut path), Some(target)) = (path, input.target_node) else {
        return Err(Error::Invalid(
            "reusing output requires a target node".into(),
        ));
    };
    path.remove(target);
    if definition
        .nodes
        .iter()
        .any(|node| node.kind == wormation_engine::APPROVAL_KIND && path.contains(node.id.as_str()))
    {
        return Err(Error::Conflict(
            "upstream approvals cannot be reused; use Run through this node",
        ));
    }
    let mut tx = pool.begin().await.map_err(wormation_db::DbError::from)?;
    let source = queue::reuse_source(&mut *tx, tenant, input.flow, source_id)
        .await?
        .ok_or(Error::Conflict(
            "select a finished run with retained output from this flow",
        ))?;
    let old_trigger = source
        .definition
        .select_trigger(registry, source.trigger_node.as_deref())
        .map_err(|error| Error::Invalid(error.to_string()))?;
    if old_trigger.id != trigger.id
        || !compatible(definition, &source.definition, &path, source.manual)
    {
        return Err(Error::Conflict(
            "the upstream graph or trigger changed; use Run through this node",
        ));
    }
    let run = queue::enqueue(
        &mut *tx,
        tenant,
        input.flow,
        start,
        &source.input,
        Some(definition),
    )
    .await?
    .ok_or(Error::NotFound("flow"))?;
    let variables: sqlx::types::Json<Value> =
        sqlx::query_scalar("SELECT variables FROM runs WHERE tenant_id = $1 AND id = $2")
            .bind(tenant)
            .bind(run)
            .fetch_one(&mut *tx)
            .await
            .map_err(wormation_db::DbError::from)?;
    if source.variables.0 != variables.0 {
        return Err(Error::Conflict(
            "environment variables changed; use Run through this node",
        ));
    }
    let ancestors: Vec<_> = path.into_iter().collect();
    let copied = queue::copy_completed(&mut tx, tenant, run, source_id, Some(&ancestors)).await?;
    if copied != ancestors.len() as u64 {
        return Err(Error::Conflict(
            "the source run did not finish all upstream nodes; use Run through this node",
        ));
    }
    tx.commit().await.map_err(wormation_db::DbError::from)?;
    Ok(run)
}

fn compatible(
    current: &FlowDefinition,
    old: &FlowDefinition,
    path: &std::collections::HashSet<&str>,
    source_manual: bool,
) -> bool {
    path.iter().all(|id| {
        let Some((a, b)) = current.node(id).zip(old.node(id)) else {
            return false;
        };
        a.kind == b.kind
            && a.disabled == b.disabled
            && a.config == b.config
            && a.settings == b.settings
            && if source_manual {
                a.pin_data == b.pin_data
            } else {
                a.pin_data.is_empty()
            }
            && current.incoming(id).eq(old.incoming(id))
    })
}

pub async fn get(pool: &PgPool, tenant: Uuid, id: Uuid) -> Result<store::RunRow> {
    store::get(pool, tenant, id)
        .await?
        .ok_or(Error::NotFound("run"))
}

pub async fn list(
    pool: &PgPool,
    tenant: Uuid,
    flow: Uuid,
    limit: i64,
    offset: i64,
) -> Result<(Vec<store::RunSummary>, i64)> {
    Ok(store::list(pool, tenant, flow, limit, offset).await?)
}

#[derive(Default)]
pub struct ListExecutions<'a> {
    pub flow_id: Option<&'a str>,
    pub status: Option<&'a str>,
    pub source: Option<&'a str>,
    pub from: Option<&'a str>,
    pub to: Option<&'a str>,
    pub cursor: Option<&'a str>,
    pub limit: u32,
}

#[derive(Serialize)]
pub struct ExecutionPage {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub executions: Vec<store::ExecutionRow>,
    pub summary: Option<store::ExecutionStats>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, PartialEq, Serialize)]
struct ExecutionSelection {
    tenant: Uuid,
    flow_id: Option<Uuid>,
    status: Option<String>,
    source: Option<String>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
struct ExecutionWindow {
    from: DateTime<Utc>,
    to: DateTime<Utc>,
}

#[derive(Deserialize, Serialize)]
struct ExecutionCursor {
    selection: ExecutionSelection,
    window: ExecutionWindow,
    before: store::ExecutionKey,
}

impl ExecutionCursor {
    fn decode(value: &str) -> Result<Self> {
        let invalid =
            || Error::Invalid("invalid executions cursor; start from the first page".into());
        if value.len() > 1024 {
            return Err(invalid());
        }
        let bytes = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid())?;
        serde_json::from_slice(&bytes).map_err(|_| invalid())
    }

    fn encode(
        selection: ExecutionSelection,
        window: ExecutionWindow,
        before: store::ExecutionKey,
    ) -> String {
        let cursor = Self {
            selection,
            window,
            before,
        };
        URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&cursor).expect("execution cursor fields serialize"))
    }
}

pub async fn list_executions(
    pool: &PgPool,
    tenant: Uuid,
    input: ListExecutions<'_>,
) -> Result<ExecutionPage> {
    let flow_id = input
        .flow_id
        .map(|id| {
            id.parse()
                .map_err(|_| Error::Invalid("expected a flow UUID".into()))
        })
        .transpose()?;
    if input.status.is_some_and(|status| {
        !matches!(
            status,
            "queued" | "running" | "waiting" | "succeeded" | "failed" | "cancelled"
        )
    }) {
        return Err(Error::Invalid("invalid execution status".into()));
    }
    if input.source.is_some_and(|source| {
        source.is_empty()
            || source.len() > 64
            || !source.bytes().all(|ch| {
                ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, b'-' | b'_' | b'.')
            })
    }) {
        return Err(Error::Invalid("invalid execution trigger source".into()));
    }
    let selection = ExecutionSelection {
        tenant,
        flow_id,
        status: input.status.map(str::to_owned),
        source: input.source.map(str::to_owned),
    };
    let cursor = input.cursor.map(ExecutionCursor::decode).transpose()?;
    let parse_time = |value: &str| {
        DateTime::parse_from_rfc3339(value)
            .map(|time| time.with_timezone(&Utc))
            .map_err(|_| Error::Invalid("execution bounds must be RFC 3339 timestamps".into()))
    };
    let requested = match (input.from, input.to) {
        (Some(from), Some(to)) => Some(ExecutionWindow {
            from: parse_time(from)?,
            to: parse_time(to)?,
        }),
        (None, None) => None,
        _ => {
            return Err(Error::Invalid(
                "provide both from and to for an execution range".into(),
            ));
        }
    };
    let window = cursor
        .as_ref()
        .map(|cursor| cursor.window)
        .or(requested)
        .unwrap_or_else(|| {
            let to = Utc::now();
            ExecutionWindow {
                from: to - TimeDelta::days(1),
                to,
            }
        });
    if window.from >= window.to || window.to - window.from > TimeDelta::days(31) {
        return Err(Error::Invalid(
            "execution range must be positive and no longer than 31 days".into(),
        ));
    }
    if cursor.as_ref().is_some_and(|cursor| {
        cursor.selection != selection
            || requested.is_some_and(|requested| requested != window)
            || cursor.before.created_at < window.from
            || cursor.before.created_at >= window.to
    }) {
        return Err(Error::Invalid(
            "executions cursor does not match the filters; start from the first page".into(),
        ));
    }
    let limit = if input.limit == 0 {
        20
    } else {
        input.limit.min(100)
    };
    let filter = store::ExecutionFilter {
        tenant,
        from: window.from,
        to: window.to,
        flow: flow_id,
        status: input.status,
        source: input.source,
    };
    let (mut executions, summary) = store::execution_page(
        pool,
        &filter,
        cursor.map(|cursor| cursor.before),
        i64::from(limit) + 1,
    )
    .await?;
    let next_cursor = if executions.len() > limit as usize {
        executions.pop();
        executions.last().map(|row| {
            ExecutionCursor::encode(
                selection,
                window,
                store::ExecutionKey {
                    id: row.id,
                    created_at: row.created_at,
                },
            )
        })
    } else {
        None
    };
    Ok(ExecutionPage {
        from: window.from,
        to: window.to,
        executions,
        summary,
        next_cursor,
    })
}

pub async fn state(
    pool: &PgPool,
    tenant: Uuid,
    id: Uuid,
) -> Result<Option<(store::RunSummary, Vec<queue::NodeState>)>> {
    let Some(run) = store::status(pool, tenant, id).await? else {
        return Ok(None);
    };
    Ok(Some((run, queue::node_states(pool, tenant, id).await?)))
}

pub async fn cancel(pool: &PgPool, tenant: Uuid, id: Uuid) -> Result<wormation_db::RunStatus> {
    store::request_cancel(pool, tenant, id)
        .await?
        .ok_or(Error::Conflict("run is not active"))
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetryFrom {
    Start,
    FailedNode,
}

pub async fn retry(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    from: RetryFrom,
    use_saved_definition: bool,
) -> Result<Uuid> {
    use queue::RetryResult;

    let resume = matches!(from, RetryFrom::FailedNode);
    match queue::retry(pool, tenant, run, resume, use_saved_definition).await? {
        RetryResult::Queued(id) => Ok(id),
        RetryResult::NotFound => Err(Error::NotFound("run")),
        RetryResult::NotFailed => Err(Error::Conflict("only failed runs can be retried")),
        RetryResult::MissingOutputs => Err(Error::Conflict(
            "the run's outputs were discarded; retry from the start",
        )),
        RetryResult::ChangedDefinition => Err(Error::Conflict(
            "the saved graph changed; retry from the start or use the original graph",
        )),
        RetryResult::RequiresFreshApproval => Err(Error::Conflict(
            "approval decisions cannot be reused; retry from the start",
        )),
    }
}

#[derive(Clone, Copy)]
pub enum Side {
    Input,
    Output,
}

#[derive(Clone, Serialize)]
pub struct Source {
    pub node_id: String,
    pub port: String,
    pub to_port: String,
    pub item_count: i64,
}

pub struct Page<'a> {
    pub run: Uuid,
    pub node: &'a str,
    pub side: Side,
    pub source: &'a str,
    pub port: &'a str,
    pub offset: i64,
    pub limit: i64,
    pub max_item_bytes: Option<i32>,
}

pub struct NodeData {
    pub sources: Vec<Source>,
    pub selected: Option<Source>,
    pub items: Value,
    pub total: i64,
    pub node_state: Option<queue::NodeState>,
    pub data_discarded: bool,
    pub node_disabled: bool,
}

pub async fn node_data(
    pool: &PgPool,
    registry: &Registry,
    tenant: Uuid,
    page: Page<'_>,
) -> Result<NodeData> {
    let run = get(pool, tenant, page.run).await?;
    let data_discarded = run
        .summary
        .data_policy
        .outputs_discarded(run.summary.status);
    let definition = run.definition.0;
    let node = definition
        .node(page.node)
        .ok_or(Error::NotFound("node in this run"))?;
    let states = queue::node_states(pool, tenant, page.run).await?;
    let state_of = |id: &str| states.iter().find(|state| state.node_id == id);
    let count = |id: &str, port: &str| state_of(id).map_or(0, |state| state.count(port));

    let sources: Vec<Source> = match page.side {
        Side::Input => definition
            .incoming(page.node)
            .map(|edge| Source {
                node_id: edge.from.clone(),
                port: edge.from_port.clone(),
                to_port: edge.to_port.clone(),
                item_count: count(&edge.from, &edge.from_port),
            })
            .collect(),
        Side::Output => {
            let mut ports = registry.output_ports(node);
            if let Some(state) = state_of(page.node) {
                for port in state.item_counts.0.keys() {
                    if !ports.contains(port) {
                        ports.push(port.clone());
                    }
                }
            }
            ports
                .into_iter()
                .map(|port| Source {
                    node_id: node.id.clone(),
                    item_count: count(&node.id, &port),
                    port,
                    to_port: String::new(),
                })
                .collect()
        }
    };
    let selected = sources
        .iter()
        .find(|source| source.node_id == page.source && source.port == page.port)
        .or_else(|| sources.iter().find(|source| source.item_count > 0))
        .or_else(|| sources.first())
        .cloned();
    let (total, items) = match &selected {
        Some(source) if source.item_count > 0 && !data_discarded => store::output_page(
            pool,
            tenant,
            page.run,
            &source.node_id,
            &source.port,
            store::OutputPage {
                offset: page.offset,
                limit: page.limit,
                max_item_bytes: page.max_item_bytes,
            },
        )
        .await?
        .unwrap_or((0, json!([]))),
        _ => (0, json!([])),
    };
    let node_state = states.into_iter().find(|state| state.node_id == node.id);
    Ok(NodeData {
        sources,
        selected,
        items,
        total,
        node_state,
        data_discarded,
        node_disabled: node.disabled,
    })
}
