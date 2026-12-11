use rustmation_auth::Scope;
use rustmation_db::plugins;
use tonic::{Request, Response, Status};

use super::{
    db_err,
    pb::{self, plugin_service_server::PluginService},
};
use crate::{AppState, auth};

pub struct PluginApi(AppState);

impl PluginApi {
    pub fn new(state: AppState) -> Self {
        Self(state)
    }
}

fn to_pb(version: plugins::Version) -> pb::PluginVersion {
    pb::PluginVersion {
        package: version.package,
        version: version.version,
        digest: hex::encode(version.digest),
        kinds: version.kinds,
        requested_hosts: version.requested_hosts,
        approved_hosts: version.approved_hosts,
        requests_credential: version.requests_credential,
        allow_credential: version.allow_credential,
        enabled: version.enabled,
    }
}

#[tonic::async_trait]
impl PluginService for PluginApi {
    async fn list_plugins(
        &self,
        req: Request<pb::ListPluginsRequest>,
    ) -> Result<Response<pb::ListPluginsResponse>, Status> {
        let tenant = auth::require_scope(&req, Scope::Admin)?.tenant_id;
        let plugins = plugins::list(&self.0.pool, tenant).await.map_err(db_err)?;
        Ok(Response::new(pb::ListPluginsResponse {
            plugins: plugins.into_iter().map(to_pb).collect(),
        }))
    }

    async fn upload_plugin(
        &self,
        req: Request<pb::UploadPluginRequest>,
    ) -> Result<Response<pb::UploadPluginResponse>, Status> {
        let tenant = auth::require_scope(&req, Scope::Admin)?.tenant_id;
        let req = req.into_inner();
        if req.manifest_json.len() > 16 * 1024 {
            return Err(Status::invalid_argument("plugin manifest exceeds 16 KiB"));
        }
        let manifest = serde_json::from_str(&req.manifest_json).map_err(|error| {
            Status::invalid_argument(format!("invalid plugin manifest: {error}"))
        })?;
        let component: std::sync::Arc<[u8]> = req.component.into();
        let prepared = self
            .0
            .plugins
            .prepare(manifest, component.clone())
            .await
            .map_err(|error| Status::invalid_argument(format!("{error:#}")))?;
        let hosts: Vec<_> = prepared.manifest.hosts.into_iter().collect();
        let result = plugins::upload(
            &self.0.pool,
            tenant,
            plugins::Upload {
                package: &prepared.manifest.id,
                version: &prepared.manifest.version,
                digest: &prepared.digest,
                kinds: &prepared.qualified_kinds,
                hosts: &hosts,
                credential: prepared.manifest.http_credential,
                component: &component,
            },
        )
        .await
        .map_err(db_err)?;
        match result {
            plugins::UploadResult::Installed(version) => {
                Ok(Response::new(pb::UploadPluginResponse {
                    plugin: Some(to_pb(version)),
                }))
            }
            plugins::UploadResult::Limit => Err(Status::resource_exhausted(
                "tenant can store up to 16 plugin versions",
            )),
            plugins::UploadResult::Conflict => Err(Status::already_exists(
                "this package version is already installed",
            )),
        }
    }

    async fn set_plugin_activation(
        &self,
        req: Request<pb::SetPluginActivationRequest>,
    ) -> Result<Response<pb::SetPluginActivationResponse>, Status> {
        let tenant = auth::require_scope(&req, Scope::Admin)?.tenant_id;
        let req = req.into_inner();
        if req.hosts.len() > 32 {
            return Err(Status::invalid_argument("approve up to 32 requested hosts"));
        }
        let plugin = plugins::activate(
            &self.0.pool,
            tenant,
            plugins::Activation {
                package: &req.package,
                version: &req.version,
                enabled: req.enabled,
                hosts: &req.hosts,
                credential: req.allow_credential,
            },
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            Status::failed_precondition("plugin not installed or capability not requested")
        })?;
        Ok(Response::new(pb::SetPluginActivationResponse {
            plugin: Some(to_pb(plugin)),
        }))
    }

    async fn delete_plugin(
        &self,
        req: Request<pb::DeletePluginRequest>,
    ) -> Result<Response<pb::DeletePluginResponse>, Status> {
        let tenant = auth::require_scope(&req, Scope::Admin)?.tenant_id;
        let req = req.into_inner();
        if !plugins::delete(&self.0.pool, tenant, &req.package, &req.version)
            .await
            .map_err(db_err)?
        {
            return Err(Status::failed_precondition(
                "disable the installed plugin before removing it",
            ));
        }
        Ok(Response::new(pb::DeletePluginResponse {}))
    }
}
