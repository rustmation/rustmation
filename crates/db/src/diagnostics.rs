use chrono::{DateTime, Utc};

use crate::{PgPool, Result};

#[derive(sqlx::FromRow)]
pub struct DatabaseStats {
    pub name: String,
    pub server_version: String,
    pub size_bytes: i64,
    pub connections: i32,
    pub committed_transactions: i64,
    pub rolled_back_transactions: i64,
    pub buffer_hit_percent: Option<f64>,
    pub stats_reset_at: Option<DateTime<Utc>>,
}

/// Installation-wide metadata for the database backing this pool.
pub async fn database_stats(pool: &PgPool) -> Result<DatabaseStats> {
    Ok(sqlx::query_as(
        "SELECT datname::text AS name,
                current_setting('server_version') AS server_version,
                pg_database_size(datname) AS size_bytes,
                numbackends AS connections,
                xact_commit AS committed_transactions,
                xact_rollback AS rolled_back_transactions,
                100.0 * blks_hit::double precision /
                    NULLIF(blks_hit::double precision + blks_read, 0) AS buffer_hit_percent,
                stats_reset AS stats_reset_at
         FROM pg_stat_database
         WHERE datname = current_database()",
    )
    .fetch_one(pool)
    .await?)
}
