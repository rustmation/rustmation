mod environment;
mod logo;

use std::time::Duration;

use rustmation_db::{PgPool, appearance, diagnostics::database_stats, workers};
use rustmation_observability::process::{ProcessUsage, sample_usage};
use tokio::{sync::watch, time::timeout};
use tonic::{Request, Response, Status, metadata::MetadataValue};

use super::{
    db_err,
    pb::{self, system_service_server::SystemService},
};
use crate::auth;

pub struct SystemApi {
    pool: PgPool,
    credential_key_id: Option<String>,
    process: watch::Receiver<Option<ProcessUsage>>,
}

impl SystemApi {
    pub fn new(pool: PgPool, credential_key: Option<&rustmation_credentials::SealKey>) -> Self {
        Self {
            pool,
            credential_key_id: credential_key.map(rustmation_credentials::SealKey::id),
            process: sample_usage(),
        }
    }
}

#[tonic::async_trait]
impl SystemService for SystemApi {
    async fn list_workers(
        &self,
        req: Request<pb::ListWorkersRequest>,
    ) -> Result<Response<pb::ListWorkersResponse>, Status> {
        if !auth::installation_admin(auth::principal(&req)?) {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }
        let workers = workers::list(&self.pool)
            .await
            .map_err(db_err)?
            .into_iter()
            .map(|worker| pb::WorkerRegistration {
                instance_id: worker.instance_id.to_string(),
                worker_id: worker.worker_id,
                version: worker.version,
                build_commit: worker.build_commit,
                last_seen_at: worker.last_seen_at.to_rfc3339(),
                online: worker.online,
                credential_key_status: credential_key_status(
                    self.credential_key_id.as_deref(),
                    worker.credential_key_id.as_deref(),
                ) as i32,
            })
            .collect();
        Ok(Response::new(pb::ListWorkersResponse { workers }))
    }

    async fn list_deployment_environment(
        &self,
        req: Request<pb::ListDeploymentEnvironmentRequest>,
    ) -> Result<Response<pb::ListDeploymentEnvironmentResponse>, Status> {
        if !auth::installation_admin(auth::principal(&req)?) {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }
        let mut response = Response::new(pb::ListDeploymentEnvironmentResponse {
            variables: environment::list(|name| std::env::var_os(name)),
        });
        response
            .metadata_mut()
            .insert("cache-control", MetadataValue::from_static("no-store"));
        Ok(response)
    }

    async fn get_appearance_defaults(
        &self,
        _req: Request<pb::GetAppearanceDefaultsRequest>,
    ) -> Result<Response<pb::GetAppearanceDefaultsResponse>, Status> {
        let settings = appearance::defaults(&self.pool).await.map_err(db_err)?;
        let defaults = pb::AppearanceDefaults {
            light_scheme: light_scheme(settings.light_scheme)
                .unwrap_or(pb::LightColorScheme::Default) as i32,
            dark_scheme: dark_scheme(settings.dark_scheme).unwrap_or(pb::DarkColorScheme::Default)
                as i32,
        };
        Ok(Response::new(pb::GetAppearanceDefaultsResponse {
            defaults: Some(defaults),
            logo: settings.into_logo().map(logo::to_proto),
        }))
    }

    async fn set_appearance_defaults(
        &self,
        req: Request<pb::SetAppearanceDefaultsRequest>,
    ) -> Result<Response<pb::SetAppearanceDefaultsResponse>, Status> {
        if !auth::installation_admin(auth::principal(&req)?) {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }
        let defaults = req
            .into_inner()
            .defaults
            .ok_or_else(|| Status::invalid_argument("appearance defaults are required"))?;
        light_scheme(defaults.light_scheme)
            .ok_or_else(|| Status::invalid_argument("select a valid light color scheme"))?;
        dark_scheme(defaults.dark_scheme)
            .ok_or_else(|| Status::invalid_argument("select a valid dark color scheme"))?;
        appearance::set_defaults(&self.pool, defaults.light_scheme, defaults.dark_scheme)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::SetAppearanceDefaultsResponse {
            defaults: Some(defaults),
        }))
    }

    async fn set_instance_logo(
        &self,
        req: Request<pb::SetInstanceLogoRequest>,
    ) -> Result<Response<pb::SetInstanceLogoResponse>, Status> {
        if !auth::installation_admin(auth::principal(&req)?) {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }
        use pb::set_instance_logo_request::Change;
        let logo = match req.into_inner().change {
            Some(Change::Upload(data)) => Some(logo::validate_upload(data).await?),
            Some(Change::Reset(())) => None,
            None => return Err(Status::invalid_argument("choose a logo to upload or reset")),
        };
        appearance::set_logo(&self.pool, logo.as_ref())
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::SetInstanceLogoResponse {
            logo: logo.map(logo::to_proto),
        }))
    }

    async fn get_system_status(
        &self,
        req: Request<pb::GetSystemStatusRequest>,
    ) -> Result<Response<pb::GetSystemStatusResponse>, Status> {
        if !auth::installation_admin(auth::principal(&req)?) {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }

        let query_timeout = Duration::from_secs(3);
        let (database, configuration) = tokio::join!(
            timeout(query_timeout, database_stats(&self.pool)),
            timeout(
                query_timeout,
                workers::online_credential_keys(&self.pool, self.credential_key_id.as_deref())
            )
        );
        let database = match database {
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
        let configuration = match configuration {
            Ok(Ok(keys)) => Some(pb::SystemConfigurationStatus {
                server_credential_key_configured: self.credential_key_id.is_some(),
                online_workers: keys.online_workers,
                workers_missing_credential_key: keys.missing,
                workers_mismatched_credential_key: keys.mismatched,
                workers_without_credential_key_report: keys.unreported,
            }),
            Ok(Err(error)) => {
                tracing::warn!(%error, "could not read worker configuration status");
                None
            }
            Err(_) => {
                tracing::warn!("worker configuration status query timed out");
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
            configuration,
        }))
    }
}

fn credential_key_status(
    server: Option<&str>,
    worker: Option<&str>,
) -> pb::WorkerCredentialKeyStatus {
    use pb::WorkerCredentialKeyStatus::*;
    match (server, worker) {
        (_, None) => Unspecified,
        (_, Some("")) => Missing,
        (None, Some(_)) => NoServerKey,
        (Some(server), Some(worker)) if server == worker => MatchesServer,
        (Some(_), Some(_)) => DiffersFromServer,
    }
}

fn light_scheme(value: i32) -> Option<pb::LightColorScheme> {
    pb::LightColorScheme::try_from(value)
        .ok()
        .filter(|scheme| *scheme != pb::LightColorScheme::Unspecified)
}

fn dark_scheme(value: i32) -> Option<pb::DarkColorScheme> {
    pb::DarkColorScheme::try_from(value)
        .ok()
        .filter(|scheme| *scheme != pb::DarkColorScheme::Unspecified)
}
