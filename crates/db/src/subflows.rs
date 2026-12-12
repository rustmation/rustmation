use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::types::Json;
use wormation_engine::FlowDefinition;
use wormation_observability::trace_parent;
use wormation_triggers::subflow::{self, MAX_CALLS, MAX_DEPTH, Target};

use crate::{
    PgPool, Result, RunStatus, Uuid, packages,
    queue::{self, Claim},
};

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("select a saved flow in this tenant with a Sub-flow trigger")]
    Target,
    #[error(
        "package entry {entry} on {package}@{version} is not installed with the selected digest"
    )]
    PackageTarget {
        package: String,
        version: String,
        entry: String,
    },
    #[error("package variable {0:?} is missing in the installed environment")]
    PackageVariable(String),
    #[error("package result item {index}: {message}")]
    PackageOutput { index: usize, message: String },
    #[error("sub-flow depth reached the limit of {MAX_DEPTH}")]
    Depth,
    #[error("expected between 1 and {MAX_CALLS} sub-flow calls")]
    Fanout,
    #[error("sub-flow inputs exceed the node byte limit")]
    InputSize,
    #[error("sub-flow outputs exceed the node byte limit")]
    OutputSize,
    #[error("sub-flow inputs must be JSON objects")]
    Item,
    #[error("sub-flow run {id} {status}: {error}")]
    Child {
        id: Uuid,
        status: &'static str,
        error: String,
    },
    #[error("at least one sub-flow is still running at the deadline")]
    Timeout,
    #[error(transparent)]
    Trigger(#[from] wormation_triggers::Error),
    #[error(transparent)]
    Database(#[from] crate::DbError),
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error.into())
    }
}

pub enum Dispatch {
    Waiting,
    ChildIds(Vec<Uuid>),
    Items(Vec<Value>),
}

pub struct Call<'a> {
    pub claim: Claim,
    pub tenant: Uuid,
    pub node: &'a str,
    /// Execute Flow uses its node ID; agents use a separate key per tool call.
    pub key: &'a str,
    pub attempt: i32,
    pub target: &'a Target,
    pub inputs: &'a [Value],
    pub wait: bool,
    pub deadline: Option<DateTime<Utc>>,
    pub byte_limit: usize,
}

pub struct BatchPosition {
    /// One-based, in input order.
    pub ordinal: i32,
    pub flow_version: Option<i64>,
    pub collect_results: bool,
}

#[derive(sqlx::FromRow)]
pub struct BatchProgress {
    pub enqueued: i32,
    pub succeeded: i32,
    pub failed: i32,
    pub output_bytes: i64,
    pub flow_version: Option<i64>,
    pub last_child: Option<Uuid>,
    pub last_status: Option<RunStatus>,
    pub last_error: Option<String>,
}

/// Terminal child records are the checkpoint, including when a child run is pruned.
pub async fn batch_progress(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    node: &str,
    attempt: i32,
) -> Result<BatchProgress> {
    Ok(sqlx::query_as(
        "WITH batches AS NOT MATERIALIZED (
             SELECT ordinal, child_run_id, status, error, output_bytes, flow_version
             FROM subflow_calls WHERE tenant_id = $1 AND parent_run_id = $2
                 AND node_id = $3 AND attempt = $4
         ), totals AS (
             SELECT count(*)::int AS enqueued,
                   (count(*) FILTER (WHERE status = 'succeeded'))::int AS succeeded,
                   (count(*) FILTER (WHERE status IN ('failed', 'cancelled')))::int AS failed,
                    coalesce(sum(output_bytes), 0) AS output_bytes,
                    min(flow_version) AS flow_version
             FROM batches
         )
         SELECT totals.*, last.child_run_id AS last_child, last.status AS last_status,
                 last.error AS last_error
         FROM totals LEFT JOIN LATERAL (
             SELECT child_run_id, status, error FROM batches ORDER BY ordinal DESC LIMIT 1
         ) last ON true",
    )
    .bind(tenant)
    .bind(run)
    .bind(node)
    .bind(attempt)
    .fetch_one(pool)
    .await?)
}

pub async fn batch_results(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    node: &str,
    attempt: i32,
) -> Result<Vec<Value>> {
    use futures_util::TryStreamExt;

    let mut outputs = sqlx::query_scalar::<_, Json<Vec<Value>>>(
        "SELECT output FROM subflow_calls WHERE tenant_id = $1 AND parent_run_id = $2
            AND node_id = $3 AND attempt = $4 AND status = 'succeeded' AND output IS NOT NULL
         ORDER BY ordinal",
    )
    .bind(tenant)
    .bind(run)
    .bind(node)
    .bind(attempt)
    .fetch(pool);
    let mut results = Vec::new();
    while let Some(Json(items)) = outputs.try_next().await? {
        results.extend(items);
    }
    Ok(results)
}

#[derive(sqlx::FromRow)]
struct Child {
    child_run_id: Uuid,
    status: Option<RunStatus>,
    output_bytes: i32,
    error: Option<String>,
}

/// Atomically publish all children and park the parent when results are needed.
/// A claim recovered after publication reuses the recorded batch.
pub async fn dispatch(pool: &PgPool, call: Call<'_>) -> std::result::Result<Dispatch, Error> {
    dispatch_at(pool, call, None).await
}

pub async fn dispatch_batch(
    pool: &PgPool,
    call: Call<'_>,
    position: BatchPosition,
) -> std::result::Result<Dispatch, Error> {
    dispatch_at(pool, call, Some(position)).await
}

async fn dispatch_at(
    pool: &PgPool,
    call: Call<'_>,
    batch: Option<BatchPosition>,
) -> std::result::Result<Dispatch, Error> {
    let ordinal = batch.as_ref().map_or(0, |batch| batch.ordinal);
    let pinned_version = batch.as_ref().and_then(|batch| batch.flow_version);
    let retain_output = batch
        .as_ref()
        .map_or(call.wait, |batch| batch.collect_results);
    let mut tx = pool.begin().await?;
    let (depth, caller_release): (i16, Option<Uuid>) = sqlx::query_as(
        "SELECT p.depth, f.package_release_id FROM runs p
         JOIN flows f ON f.tenant_id = p.tenant_id AND f.id = p.flow_id
         WHERE p.tenant_id = $1 AND p.id = $2 AND p.status = 'running'
           AND p.attempts = $3 AND NOT p.cancel_requested FOR UPDATE OF p",
    )
    .bind(call.tenant)
    .bind(call.claim.id)
    .bind(call.claim.attempt)
    .fetch_one(&mut *tx)
    .await?;
    let (flow, entry) = match call.target {
        Target::Flow(flow) => (*flow, None),
        Target::Package(reference) => {
            let entry = packages::resolve(&mut *tx, call.tenant, reference)
                .await?
                .ok_or_else(|| Error::PackageTarget {
                    package: reference.release.package.clone(),
                    version: reference.release.version.clone(),
                    entry: reference.entry.clone(),
                })?;
            (entry.member, Some(entry))
        }
    };
    let children: Vec<Child> = sqlx::query_as(
        "SELECT child_run_id, status, output_bytes, error FROM subflow_calls
          WHERE tenant_id = $1 AND parent_run_id = $2 AND node_id = $3 AND attempt = $4
            AND ($5 = 0 OR ordinal = $5)
         ORDER BY ordinal",
    )
    .bind(call.tenant)
    .bind(call.claim.id)
    .bind(call.key)
    .bind(call.attempt)
    .bind(ordinal)
    .fetch_all(&mut *tx)
    .await?;
    if !children.is_empty() {
        tx.commit().await?;
        return collect(pool, &call, children, entry.as_ref()).await;
    }
    if depth >= MAX_DEPTH {
        return Err(Error::Depth);
    }
    if call.inputs.is_empty() || call.inputs.len() > MAX_CALLS {
        return Err(Error::Fanout);
    }
    let (definition, target_version, target_release): (Json<FlowDefinition>, i64, Option<Uuid>) = sqlx::query_as(
        "SELECT coalesce(v.definition, f.definition), coalesce(v.version, f.draft_version), f.package_release_id
         FROM runs parent JOIN flows f ON f.tenant_id = parent.tenant_id AND f.id = $2
         LEFT JOIN flow_versions v ON v.tenant_id = f.tenant_id AND v.flow_id = f.id
             AND v.version = coalesce($4, CASE WHEN f.package_release_id IS NOT NULL THEN f.draft_version
                                              WHEN parent.mode <> 'manual' THEN f.published_version END)
         WHERE parent.tenant_id = $1 AND parent.id = $3
           AND f.archive_id IS NULL
           AND (($5::uuid IS NOT NULL AND f.package_release_id = $5)
                OR ($5::uuid IS NULL AND (f.package_name IS NULL AND $6::uuid IS NULL
                                         OR f.package_release_id = $6)))
           AND (v.version IS NOT NULL OR (parent.mode = 'manual' AND $4::bigint IS NULL))
         FOR SHARE OF f",
    )
    .bind(call.tenant)
    .bind(flow)
    .bind(call.claim.id)
    .bind(pinned_version)
    .bind(entry.as_ref().map(|entry| entry.release_id))
    .bind(caller_release)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::Target)?;
    if let Some(release) = target_release {
        let missing: Option<String> = sqlx::query_scalar(
            "SELECT required.name FROM flow_package_releases r
             CROSS JOIN LATERAL unnest(r.variables) AS required(name)
             WHERE r.tenant_id = $1 AND r.id = $2 AND NOT EXISTS (
                 SELECT 1 FROM environment_variables v
                 WHERE v.tenant_id = r.tenant_id AND v.environment = r.environment AND v.name = required.name
                 FOR KEY SHARE OF v
             ) LIMIT 1",
        )
        .bind(call.tenant).bind(release).fetch_optional(&mut *tx).await?;
        if let Some(missing) = missing {
            return Err(Error::PackageVariable(missing));
        }
    }
    let trigger = definition
        .0
        .nodes
        .iter()
        .find(|node| {
            node.kind == subflow::KIND
                && (target_release.is_none() || !node.disabled)
                && entry
                    .as_ref()
                    .is_none_or(|entry| entry.trigger_node == node.id)
        })
        .ok_or(Error::Target)?;
    let contract = subflow::Trigger::parse(&trigger.config)?;
    for input in call.inputs {
        if let Some(items) = input.as_array() {
            for item in items {
                validate_item(&contract, item)?;
            }
        } else {
            validate_item(&contract, input)?;
        }
    }
    let inputs = serde_json::to_string(call.inputs).map_err(crate::DbError::from)?;
    if inputs.len() > call.byte_limit {
        return Err(Error::InputSize);
    }
    let ids = sqlx::query_scalar(
        "WITH children AS (
             INSERT INTO runs (tenant_id, flow_id, trigger, mode, input, definition,
                               trace_parent, data_policy, trigger_node, settings,
                                parent_run_id, parent_node_id, parent_ordinal, depth, awaited_by_parent,
                                flow_version, variables, internal_table_access, internal_table_actor)
             SELECT f.tenant_id, f.id, 'subflow', p.mode, i.input, coalesce(v.definition, f.definition), $6,
                     CASE WHEN p.mode = 'manual' THEN 'full'::execution_data_policy
                          ELSE coalesce((effective.settings->>'data_policy')::execution_data_policy, s.data_policy, 'on_error')
                      END, $7, effective.settings, p.id, $4,
                      i.ordinal::integer + greatest($11 - 1, 0), p.depth + 1, $8,
                      coalesce(v.version, f.draft_version),
                      rustmation_package_variables(f.tenant_id, f.package_release_id, effective.settings),
                      CASE WHEN p.mode <> 'manual' THEN coalesce(v.internal_table_access, 0)
                           WHEN f.package_release_id IS NOT NULL THEN least(p.internal_table_access, coalesce(v.internal_table_access, 0))
                           ELSE p.internal_table_access END,
                      CASE WHEN p.mode = 'manual' THEN p.internal_table_actor ELSE v.internal_table_actor END
               FROM runs p JOIN flows f ON f.tenant_id = p.tenant_id AND f.id = $3
               LEFT JOIN tenant_settings s ON s.tenant_id = f.tenant_id
                LEFT JOIN flow_versions v ON v.tenant_id = f.tenant_id AND v.flow_id = f.id
                    AND v.version = coalesce($12, CASE WHEN p.mode <> 'manual' THEN f.published_version END)
               CROSS JOIN LATERAL (SELECT coalesce(v.settings, f.settings) AS settings) effective
               CROSS JOIN jsonb_array_elements($5::jsonb) WITH ORDINALITY i(input, ordinal)
              WHERE p.id = $2 AND p.tenant_id = $1
              RETURNING id, parent_ordinal, flow_version
          ), calls AS (
               INSERT INTO subflow_calls (tenant_id, parent_run_id, node_id, attempt, ordinal, child_run_id, wait,
                                          flow_version, result_node, result_port, package_release_id)
               SELECT $1, $2, $10, $9, parent_ordinal, id, $13,
                      CASE WHEN $11 > 0 OR $16::uuid IS NOT NULL THEN flow_version END, $14, $15, $16 FROM children
         )
         SELECT id FROM children ORDER BY parent_ordinal",
    )
    .bind(call.tenant).bind(call.claim.id).bind(flow).bind(call.node).bind(&inputs)
    .bind(trace_parent()).bind(&trigger.id).bind(call.wait).bind(call.attempt).bind(call.key)
    .bind(ordinal).bind(target_version).bind(retain_output)
    .bind(entry.as_ref().map(|entry| &entry.result_node))
    .bind(entry.as_ref().map(|entry| &entry.result_port))
    .bind(entry.as_ref().map(|entry| entry.release_id))
    .fetch_all(&mut *tx).await?;
    sqlx::query(
        "UPDATE runs SET has_subflows = true WHERE tenant_id = $1 AND id = $2 AND NOT has_subflows",
    )
    .bind(call.tenant)
    .bind(call.claim.id)
    .execute(&mut *tx)
    .await?;
    if call.wait {
        // A deadline remains claimable even if a child never completes.
        // Without one, the batch's final status makes the parent claimable.
        let deadline = call
            .deadline
            .unwrap_or_else(|| Utc::now() + chrono::Duration::days(1));
        queue::set_node(
            &mut *tx,
            call.claim,
            call.node,
            RunStatus::Waiting,
            None,
            call.deadline,
            None,
        )
        .await?;
        sqlx::query(
            "UPDATE runs SET status = 'waiting', worker_id = NULL, run_after = $5,
                    awaiting_node = $3, awaiting_attempt = $4 WHERE tenant_id = $1 AND id = $2",
        )
        .bind(call.tenant)
        .bind(call.claim.id)
        .bind(call.key)
        .bind(call.attempt)
        .bind(deadline)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(if call.wait {
        Dispatch::Waiting
    } else {
        Dispatch::ChildIds(ids)
    })
}

fn validate_item(contract: &subflow::Trigger, item: &Value) -> std::result::Result<(), Error> {
    if !item.is_object() {
        return Err(Error::Item);
    }
    Ok(contract.validate_item(item)?)
}

async fn collect(
    pool: &PgPool,
    call: &Call<'_>,
    children: Vec<Child>,
    entry: Option<&packages::Entry>,
) -> std::result::Result<Dispatch, Error> {
    if !call.wait {
        return Ok(Dispatch::ChildIds(
            children
                .into_iter()
                .map(|child| child.child_run_id)
                .collect(),
        ));
    }
    if children.iter().any(|child| child.status.is_none()) {
        for child in children.iter().filter(|child| child.status.is_none()) {
            crate::runs::request_cancel(pool, call.tenant, child.child_run_id).await?;
        }
        return Err(Error::Timeout);
    }
    let mut bytes = 2usize;
    for child in &children {
        let status = child.status.expect("terminal statuses checked");
        if status != RunStatus::Succeeded {
            return Err(Error::Child {
                id: child.child_run_id,
                status: status.as_str(),
                error: child
                    .error
                    .clone()
                    .unwrap_or_else(|| "no error details".into()),
            });
        }
        bytes = bytes.saturating_add(child.output_bytes as usize);
    }
    if bytes > call.byte_limit {
        return Err(Error::OutputSize);
    }
    let mut output = Vec::new();
    // Load one child result at a time; the aggregate is bounded above.
    for child in children.into_iter().filter(|child| child.output_bytes > 0) {
        let result: Option<Json<Vec<Value>>> = sqlx::query_scalar(
            "SELECT output FROM subflow_calls WHERE tenant_id = $1 AND parent_run_id = $2 AND child_run_id = $3",
        )
        .bind(call.tenant).bind(call.claim.id).bind(child.child_run_id).fetch_one(pool).await?;
        if let Some(Json(items)) = result {
            if let Some(entry) = entry {
                validate_package_items(entry, &items)?;
            }
            output.extend(items);
        }
    }
    Ok(Dispatch::Items(output))
}

pub fn validate_package_items(
    entry: &packages::Entry,
    items: &[Value],
) -> std::result::Result<(), Error> {
    for (index, item) in items.iter().enumerate() {
        let result = if item.is_object() {
            entry
                .output_schema
                .0
                .validate_item(item)
                .map_err(|error| error.to_string())
        } else {
            Err("expected a JSON object".into())
        };
        result.map_err(|message| Error::PackageOutput { index, message })?;
    }
    Ok(())
}

pub async fn release(pool: &PgPool, tenant: Uuid, run: Uuid, node: &str) -> Result<()> {
    sqlx::query(
        "UPDATE subflow_calls SET wait = false, output = NULL, output_bytes = 0
         WHERE tenant_id = $1 AND parent_run_id = $2 AND node_id = $3 AND wait",
    )
    .bind(tenant)
    .bind(run)
    .bind(node)
    .execute(pool)
    .await?;
    Ok(())
}
