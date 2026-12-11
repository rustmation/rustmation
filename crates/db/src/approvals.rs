//! Durable human decisions, fenced by the same run lock as cancellation and claims.

use chrono::{DateTime, Utc};

use crate::{PgPool, Result, RunStatus, Uuid, queue};

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "approval_status", rename_all = "snake_case")]
pub enum Status {
    Pending,
    Approved,
    Rejected,
    Timeout,
    Closed,
}

#[derive(Clone, Copy)]
pub enum Decision {
    Approve,
    Reject,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecisionResult {
    Recorded,
    Unavailable,
    Closed,
}

pub struct Request<'a> {
    pub approver_email: &'a str,
    pub prompt: &'a str,
    pub timeout_seconds: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Advance {
    Parked,
    Resolved(Status),
    InvalidApprover,
    LostClaim,
}

pub async fn advance(
    pool: &PgPool,
    tenant: Uuid,
    claim: queue::Claim,
    node: &str,
    request: Request<'_>,
    run_deadline: Option<DateTime<Utc>>,
) -> Result<Advance> {
    let mut tx = pool.begin().await?;
    let owned = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM runs WHERE tenant_id = $1 AND id = $2
          AND attempts = $3 AND status = 'running' AND NOT cancel_requested FOR UPDATE",
    )
    .bind(tenant)
    .bind(claim.id)
    .bind(claim.attempt)
    .fetch_optional(&mut *tx)
    .await?;
    if owned.is_none() {
        return Ok(Advance::LostClaim);
    }

    let existing: Option<(Status, DateTime<Utc>)> = sqlx::query_as(
        "SELECT status, expires_at FROM run_approvals
          WHERE tenant_id = $1 AND run_id = $2 AND node_id = $3",
    )
    .bind(tenant)
    .bind(claim.id)
    .bind(node)
    .fetch_optional(&mut *tx)
    .await?;
    let expires_at = match existing {
        Some((Status::Pending, expires_at)) => expires_at,
        Some((status, _)) => return Ok(Advance::Resolved(status)),
        None => {
            let expires_at: Option<DateTime<Utc>> = sqlx::query_scalar(
                "INSERT INTO run_approvals (tenant_id, run_id, node_id, approver_id, prompt, expires_at)
                 SELECT $1, $2, $3, m.user_id, $5,
                        least(statement_timestamp() + $6::integer * interval '1 second', $7::timestamptz)
                   FROM memberships m JOIN users u ON u.id = m.user_id
                  WHERE m.tenant_id = $1 AND m.role <> 'viewer' AND lower(u.email) = lower($4)
                 RETURNING expires_at",
            )
            .bind(tenant)
            .bind(claim.id)
            .bind(node)
            .bind(request.approver_email)
            .bind(request.prompt)
            .bind(request.timeout_seconds)
            .bind(run_deadline)
            .fetch_optional(&mut *tx)
            .await?;
            let Some(expires_at) = expires_at else {
                return Ok(Advance::InvalidApprover);
            };
            expires_at
        }
    };

    let expired = sqlx::query(
        "UPDATE run_approvals SET status = 'timeout', decided_at = expires_at
          WHERE tenant_id = $1 AND run_id = $2 AND node_id = $3
            AND expires_at <= statement_timestamp()",
    )
    .bind(tenant)
    .bind(claim.id)
    .bind(node)
    .execute(&mut *tx)
    .await?;
    if expired.rows_affected() != 0 {
        tx.commit().await?;
        return Ok(Advance::Resolved(Status::Timeout));
    }

    queue::set_node(
        &mut *tx,
        claim,
        node,
        RunStatus::Waiting,
        None,
        Some(expires_at),
        None,
    )
    .await?;
    sqlx::query(
        "UPDATE runs SET status = 'waiting', run_after = $3, worker_id = NULL
          WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant)
    .bind(claim.id)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Advance::Parked)
}

#[derive(Debug, sqlx::FromRow)]
pub struct Review {
    pub id: Uuid,
    pub flow_id: Uuid,
    pub flow_name: String,
    pub run_id: Uuid,
    pub node_id: String,
    pub prompt: String,
    pub status: Status,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub decided_by: Option<Uuid>,
    pub decided_at: Option<DateTime<Utc>>,
}

pub const PAGE_SIZE: usize = 30;

pub async fn list(
    pool: &PgPool,
    tenant: Uuid,
    user: Uuid,
    run_id: Option<Uuid>,
    offset: u32,
) -> Result<Vec<Review>> {
    Ok(sqlx::query_as(
        "SELECT a.id, r.flow_id, f.name AS flow_name, a.run_id, a.node_id, a.prompt,
                a.created_at, a.expires_at, a.decided_by,
                CASE WHEN a.status <> 'pending' THEN a.status
                     WHEN r.cancel_requested OR r.status IN ('failed', 'cancelled', 'succeeded') THEN 'closed'
                     WHEN a.expires_at <= statement_timestamp() THEN 'timeout'
                     ELSE 'pending' END AS status,
                CASE WHEN a.decided_at IS NOT NULL THEN a.decided_at
                     WHEN a.expires_at <= statement_timestamp() AND NOT r.cancel_requested
                      AND (r.finished_at IS NULL OR r.finished_at >= a.expires_at) THEN a.expires_at
                     ELSE r.finished_at END AS decided_at
           FROM run_approvals a JOIN runs r ON r.tenant_id = a.tenant_id AND r.id = a.run_id
           JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
          WHERE a.tenant_id = $1 AND a.approver_id = $2 AND ($3::uuid IS NULL OR a.run_id = $3)
          ORDER BY (a.status = 'pending' AND a.expires_at > statement_timestamp()
                    AND NOT r.cancel_requested AND r.status = 'waiting') DESC,
                   a.created_at DESC, a.id DESC
          LIMIT $4 OFFSET $5",
    )
    .bind(tenant)
    .bind(user)
    .bind(run_id)
    .bind(PAGE_SIZE as i64 + 1)
    .bind(i64::from(offset))
    .fetch_all(pool)
    .await?)
}

pub async fn decide(
    pool: &PgPool,
    tenant: Uuid,
    user: Uuid,
    approval: Uuid,
    decision: Decision,
) -> Result<DecisionResult> {
    let mut tx = pool.begin().await?;
    let run: Option<Uuid> = sqlx::query_scalar(
        "SELECT r.id FROM run_approvals a JOIN runs r
              ON r.tenant_id = a.tenant_id AND r.id = a.run_id
           JOIN memberships m ON m.tenant_id = a.tenant_id AND m.user_id = a.approver_id
          WHERE a.tenant_id = $1 AND a.id = $2 AND a.approver_id = $3 AND m.role <> 'viewer'
          FOR UPDATE OF r FOR SHARE OF m",
    )
    .bind(tenant)
    .bind(approval)
    .bind(user)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(run) = run else {
        return Ok(DecisionResult::Unavailable);
    };
    let status = match decision {
        Decision::Approve => Status::Approved,
        Decision::Reject => Status::Rejected,
    };
    let changed = sqlx::query(
        "UPDATE run_approvals a SET status = $4, decided_by = $3, decided_at = statement_timestamp()
          FROM runs r, node_runs n
          WHERE a.tenant_id = $1 AND a.id = $2 AND a.status = 'pending'
            AND a.expires_at > statement_timestamp()
            AND r.tenant_id = a.tenant_id AND r.id = a.run_id
            AND r.status = 'waiting' AND NOT r.cancel_requested
            AND n.tenant_id = a.tenant_id AND n.run_id = a.run_id AND n.node_id = a.node_id
            AND n.status = 'waiting'",
    )
    .bind(tenant)
    .bind(approval)
    .bind(user)
    .bind(status)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() == 0 {
        return Ok(DecisionResult::Closed);
    }
    sqlx::query("UPDATE runs SET run_after = now() WHERE tenant_id = $1 AND id = $2")
        .bind(tenant)
        .bind(run)
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT pg_notify('runs_queued', $1::uuid::text)")
        .bind(run)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(DecisionResult::Recorded)
}
