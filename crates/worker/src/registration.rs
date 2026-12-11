use std::time::Duration;

use rustmation_db::{PgPool, Uuid, workers};
use tokio::time::{MissedTickBehavior, interval, timeout};
use tokio_util::sync::CancellationToken;

pub async fn report(
    pool: PgPool,
    instance_id: Uuid,
    worker_id: String,
    credential_key_id: String,
    shutdown: CancellationToken,
) {
    let version = env!("CARGO_PKG_VERSION");
    let build_commit = option_env!("RUSTMATION_COMPILED_COMMIT");
    let query_timeout = Duration::from_secs(3);
    let mut tick = interval(Duration::from_secs(10));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => break,
            _ = tick.tick() => {}
        }
        let report = workers::heartbeat(
            &pool,
            instance_id,
            &worker_id,
            version,
            build_commit,
            &credential_key_id,
        );
        match timeout(query_timeout, report).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(%error, %worker_id, "could not report worker heartbeat")
            }
            Err(_) => tracing::warn!(%worker_id, "worker heartbeat timed out"),
        }
    }

    match timeout(query_timeout, workers::stop(&pool, instance_id)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(%error, %worker_id, "could not mark worker offline"),
        Err(_) => tracing::warn!(%worker_id, "marking worker offline timed out"),
    }
}
