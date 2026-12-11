use std::time::Duration;

use rustmation_db::{PgPool, diagnostics::database_stats};
use rustmation_observability::process::{ProcessUsage, sample_usage};
use tokio::{sync::watch, time::timeout};
use tonic::{Request, Response, Status};

use super::pb::{self, system_service_server::SystemService};
use crate::auth;

pub struct SystemApi {
    pool: PgPool,
    process: watch::Receiver<Option<ProcessUsage>>,
}

impl SystemApi {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            process: sample_usage(),
        }
    }
}

#[tonic::async_trait]
impl SystemService for SystemApi {
    async fn get_system_status(
        &self,
        req: Request<pb::GetSystemStatusRequest>,
    ) -> Result<Response<pb::GetSystemStatusResponse>, Status> {
        if !auth::installation_admin(auth::principal(&req)?) {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }

        let database = match timeout(Duration::from_secs(3), database_stats(&self.pool)).await {
            Ok(Ok(stats)) => Some(pb::DatabaseStatus {
                name: stats.name,
                server_version: stats.server_version,
                size_bytes: stats.size_bytes,
                connections: stats.connections,
                committed_transactions: stats.committed_transactions,
                rolled_back_transactions: stats.rolled_back_transactions,
                buffer_hit_percent: stats.buffer_hit_percent,
                stats_reset_at: stats.stats_reset_at.map(|time| time.to_rfc3339()),
            }),
            Ok(Err(error)) => {
                tracing::warn!(%error, "could not read database metrics");
                None
            }
            Err(_) => {
                tracing::warn!("database metrics query timed out");
                None
            }
        };
        let server = self.process.borrow().map(|usage| pb::ServerProcessStatus {
            cpu_usage_percent: usage.cpu_usage_percent,
            resident_memory_bytes: usage.resident_memory_bytes,
        });
        let pool = pb::DatabasePoolStatus {
            open_connections: self.pool.size(),
            idle_connections: self.pool.num_idle() as u32,
            max_connections: self.pool.options().get_max_connections(),
        };
        Ok(Response::new(pb::GetSystemStatusResponse {
            server,
            database,
            pool: Some(pool),
        }))
    }
}
