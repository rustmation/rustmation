use chrono::{DateTime, Utc};
use rustmation_engine::FlowDefinition;
use rustmation_observability::trace_parent;
use rustmation_triggers::subflow::{self, MAX_CALLS, MAX_DEPTH};
use serde_json::Value;
use sqlx::types::Json;

use crate::{
    PgPool, Result, RunStatus, Uuid,
    queue::{self, Claim},
};

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("select a saved flow in this tenant with a Sub-flow trigger")]
    Target,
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
    Trigger(#[from] rustmation_triggers::Error),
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
    pub flow: Uuid,
    pub inputs: &'a [Value],
    pub wait: bool,
    pub deadline: Option<DateTime<Utc>>,
    pub byte_limit: usize,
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
    let mut tx = pool.begin().await?;
    let depth: i16 = sqlx::query_scalar(
        "SELECT depth FROM runs WHERE tenant_id = $1 AND id = $2 AND status = 'running'
           AND attempts = $3 AND NOT cancel_requested FOR UPDATE",
    )
    .bind(call.tenant)
    .bind(call.claim.id)
    .bind(call.claim.attempt)
    .fetch_one(&mut *tx)
    .await?;
    let children: Vec<Child> = sqlx::query_as(
        "SELECT child_run_id, status, output_bytes, error FROM subflow_calls
         WHERE tenant_id = $1 AND parent_run_id = $2 AND node_id = $3 AND attempt = $4
         ORDER BY ordinal",
    )
    .bind(call.tenant)
    .bind(call.claim.id)
    .bind(call.key)
    .bind(call.attempt)
    .fetch_all(&mut *tx)
    .await?;
    if !children.is_empty() {
        tx.commit().await?;
        return collect(pool, &call, children).await;
    }
    if depth >= MAX_DEPTH {
        return Err(Error::Depth);
    }
    if call.inputs.is_empty() || call.inputs.len() > MAX_CALLS {
        return Err(Error::Fanout);
    }
    let definition: Json<FlowDefinition> = sqlx::query_scalar(
        "SELECT coalesce(v.definition, f.definition)
         FROM runs parent JOIN flows f ON f.tenant_id = parent.tenant_id AND f.id = $2
         LEFT JOIN flow_versions v ON parent.mode <> 'manual' AND v.tenant_id = f.tenant_id
             AND v.flow_id = f.id AND v.version = f.published_version
         WHERE parent.tenant_id = $1 AND parent.id = $3 AND (parent.mode = 'manual' OR v.version IS NOT NULL)
         FOR SHARE OF f",
    )
    .bind(call.tenant)
    .bind(call.flow)
    .bind(call.claim.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::Target)?;
    let trigger = definition
        .0
        .nodes
        .iter()
        .find(|node| node.kind == subflow::KIND)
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
                                flow_version, variables)
             SELECT f.tenant_id, f.id, 'subflow', p.mode, i.input, coalesce(v.definition, f.definition), $6,
                     CASE WHEN p.mode = 'manual' THEN 'full'::execution_data_policy
                          ELSE coalesce((effective.settings->>'data_policy')::execution_data_policy, s.data_policy, 'on_error')
                     END, $7, effective.settings, p.id, $4, i.ordinal::integer, p.depth + 1, $8,
                     coalesce(v.version, f.draft_version), rustmation_variables(f.tenant_id, effective.settings)
               FROM runs p JOIN flows f ON f.tenant_id = p.tenant_id AND f.id = $3
               LEFT JOIN tenant_settings s ON s.tenant_id = f.tenant_id
               LEFT JOIN flow_versions v ON p.mode <> 'manual' AND v.tenant_id = f.tenant_id
                   AND v.flow_id = f.id AND v.version = f.published_version
               CROSS JOIN LATERAL (SELECT coalesce(v.settings, f.settings) AS settings) effective
               CROSS JOIN jsonb_array_elements($5::jsonb) WITH ORDINALITY i(input, ordinal)
              WHERE p.id = $2 AND p.tenant_id = $1
             RETURNING id, parent_ordinal
         ), calls AS (
             INSERT INTO subflow_calls (tenant_id, parent_run_id, node_id, attempt, ordinal, child_run_id, wait)
             SELECT $1, $2, $10, $9, parent_ordinal, id, $8 FROM children
         )
         SELECT id FROM children ORDER BY parent_ordinal",
    )
    .bind(call.tenant).bind(call.claim.id).bind(call.flow).bind(call.node).bind(&inputs)
    .bind(trace_parent()).bind(&trigger.id).bind(call.wait).bind(call.attempt).bind(call.key)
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
            output.extend(items);
        }
    }
    Ok(Dispatch::Items(output))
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
