use chrono::{DateTime, Utc};
use rustmation_triggers::Kind;
use serde_json::Value;
use sqlx::types::Json;

use crate::{PgPool, Result, Uuid, queue};

#[derive(sqlx::FromRow)]
pub struct Claim {
    pub tenant_id: Uuid,
    pub flow_id: Uuid,
    pub node_id: String,
    pub generation: Uuid,
    pub config: Json<Kind>,
    pub state: Json<Value>,
    pub next_fire_at: DateTime<Utc>,
}

/// Claim without holding a transaction while performing network or file I/O.
/// The returned timestamp also fences finish against an expired/reclaimed poll.
pub async fn claim(pool: &PgPool) -> Result<Option<Claim>> {
    Ok(sqlx::query_as(
        "WITH ready AS (
            SELECT tenant_id, flow_id, node_id FROM trigger_registrations
            WHERE kind = 'poll' AND next_fire_at <= now()
            ORDER BY next_fire_at LIMIT 1 FOR UPDATE SKIP LOCKED
         )
         UPDATE trigger_registrations r SET next_fire_at = clock_timestamp() + interval '45 seconds'
         FROM ready WHERE r.tenant_id = ready.tenant_id AND r.flow_id = ready.flow_id AND r.node_id = ready.node_id
         RETURNING r.tenant_id, r.flow_id, r.node_id, r.generation, r.config, r.state, r.next_fire_at",
    ).fetch_optional(pool).await?)
}

pub struct Event {
    pub key: [u8; 32],
    pub input: Value,
}

pub async fn finish(
    pool: &PgPool,
    claim: &Claim,
    events: Vec<Event>,
    cursor: Option<Value>,
) -> Result<Option<usize>> {
    let Kind::Poll(poll) = &claim.config.0 else {
        return Ok(None);
    };
    let mut tx = pool.begin().await?;
    let active: Option<bool> =
        sqlx::query_scalar("SELECT enabled FROM flows WHERE tenant_id = $1 AND id = $2 FOR SHARE")
            .bind(claim.tenant_id)
            .bind(claim.flow_id)
            .fetch_optional(&mut *tx)
            .await?;
    if active != Some(true) {
        return Ok(None);
    }
    let updated = sqlx::query(
        "UPDATE trigger_registrations
         SET next_fire_at = clock_timestamp() + $6 * interval '1 second',
             state = coalesce($7, state) || jsonb_build_object('lastPollAt', now())
         WHERE tenant_id = $1 AND flow_id = $2 AND node_id = $3
           AND generation = $4 AND next_fire_at = $5 AND next_fire_at > now()",
    )
    .bind(claim.tenant_id)
    .bind(claim.flow_id)
    .bind(&claim.node_id)
    .bind(claim.generation)
    .bind(claim.next_fire_at)
    .bind(i64::from(poll.interval_seconds))
    .bind(cursor.map(Json))
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Ok(None);
    }

    let mut inserted = 0;
    for event in events {
        let recorded = sqlx::query(
            "INSERT INTO trigger_deliveries (tenant_id, flow_id, generation, event_key)
             VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(claim.tenant_id)
        .bind(claim.flow_id)
        .bind(claim.generation)
        .bind(event.key.as_slice())
        .execute(&mut *tx)
        .await?;
        if recorded.rows_affected() == 0 {
            continue;
        }
        let start = queue::Start {
            node: Some(&claim.node_id),
            ..queue::Start::new(poll.label(), queue::RunMode::Trigger)
        };
        if queue::enqueue(
            &mut *tx,
            claim.tenant_id,
            claim.flow_id,
            start,
            &event.input,
            None,
        )
        .await?
        .is_some()
        {
            inserted += 1;
        }
    }
    tx.commit().await?;
    Ok(Some(inserted))
}
