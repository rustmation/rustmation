use sqlx::{Postgres, Transaction};

use crate::Result;

pub enum Task {
    ExecutionRetention = 1,
    CronScheduler = 2,
    WorkerRecovery = 3,
}

/// The transaction owns the lock, so it cannot leak into a pooled session.
pub async fn try_lock(tx: &mut Transaction<'_, Postgres>, task: Task) -> Result<bool> {
    const RUSTMATION_MAINTENANCE: i32 = 0x5255_5354;
    Ok(
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1, $2)")
            .bind(RUSTMATION_MAINTENANCE)
            .bind(task as i32)
            .fetch_one(&mut **tx)
            .await?,
    )
}
