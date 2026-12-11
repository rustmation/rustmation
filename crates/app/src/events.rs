//! Fan-out of run status notifications. One `LISTEN run_events` connection
//! per server process feeds a broadcast channel; run watchers filter it
//! by run id and re-read the (small) status rows. Payloads are run ids only.

use std::time::Duration;

use rustmation_db::{PgPool, RUN_EVENTS_CHANNEL, Uuid};
use sqlx::postgres::PgListener;
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct RunEvents {
    tx: broadcast::Sender<Uuid>,
}

impl RunEvents {
    /// Starts the listener task; it reconnects on errors.
    pub fn start(pool: PgPool) -> Self {
        let (tx, _) = broadcast::channel(1024);
        let sender = tx.clone();
        tokio::spawn(async move {
            loop {
                if let Err(err) = listen(&pool, &sender).await {
                    tracing::warn!(%err, "run event listener failed, reconnecting");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        Self { tx }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Uuid> {
        self.tx.subscribe()
    }
}

async fn listen(pool: &PgPool, tx: &broadcast::Sender<Uuid>) -> Result<(), sqlx::Error> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.listen(RUN_EVENTS_CHANNEL).await?;
    loop {
        let notification = listener.recv().await?;
        if let Ok(run_id) = notification.payload().parse() {
            // No receivers is fine: nobody watches this run.
            let _ = tx.send(run_id);
        }
    }
}
