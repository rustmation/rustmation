//! Request authentication.
//!
//! [`require_auth`] runs in front of every gRPC service (fail-closed): it
//! resolves the session cookie or bearer token to a [`Principal`] in the request
//! extensions, where handlers read it with [`principal`] / [`tenant`].
//! Login, invitation redemption, appearance defaults, and health are public.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{
    HeaderMap, HeaderValue,
    header::{AUTHORIZATION, COOKIE},
};
use axum::middleware::Next;
use axum::response::Response;
use tonic::Status;
pub use wormation_auth::Principal;
use wormation_auth::Scope;
use wormation_db::Uuid;

use crate::AppState;

pub const SESSION_COOKIE: &str = "__Host-rustmation-session";
pub const CSRF_COOKIE: &str = "__Host-rustmation-csrf";
pub const CSRF_HEADER: &str = "x-csrf-token";

fn permitted(path: &str, principal: &Principal) -> bool {
    let session = principal.session_user().is_some();
    let scoped = |scope| principal.allows(scope);
    match path {
        "/wormation.v1.AuthService/GetCurrentUser" => true,
        "/wormation.v1.AuthService/Logout"
        | "/wormation.v1.AuthService/ListApiTokens"
        | "/wormation.v1.AuthService/IssueApiToken"
        | "/wormation.v1.AuthService/RevokeApiToken"
        | "/wormation.v1.TeamService/ListTenants"
        | "/wormation.v1.TeamService/SwitchTenant"
        | "/wormation.v1.TeamService/AcceptInvitation" => session,
        "/wormation.v1.TeamService/CreateTenant"
        | "/wormation.v1.TeamService/ListInstallationTenants"
        | "/wormation.v1.SystemService/GetSystemStatus"
        | "/wormation.v1.SystemService/ListDeploymentEnvironment"
        | "/wormation.v1.SystemService/ListWorkers"
        | "/wormation.v1.SystemService/SetAppearanceDefaults"
        | "/wormation.v1.SystemService/SetInstanceLogo" => installation_admin(principal),
        "/wormation.v1.TeamService/ListMembers"
        | "/wormation.v1.TeamService/SetMember"
        | "/wormation.v1.TeamService/Invite"
        | "/wormation.v1.TeamService/SetLocalLogin"
        | "/wormation.v1.TeamService/ListAuditEvents"
        | "/wormation.v1.WorkflowEndpointService/ListWorkflowEndpoints"
        | "/wormation.v1.WorkflowEndpointService/InspectWorkflowEndpointTarget"
        | "/wormation.v1.WorkflowEndpointService/PublishWorkflowEndpoint"
        | "/wormation.v1.WorkflowEndpointService/UnpublishWorkflowEndpoint"
        | "/wormation.v1.WorkflowEndpointService/ListWorkflowEndpointTokens"
        | "/wormation.v1.WorkflowEndpointService/IssueWorkflowEndpointToken"
        | "/wormation.v1.WorkflowEndpointService/RevokeWorkflowEndpointToken"
        | "/wormation.v1.VersionService/CreateEnvironment"
        | "/wormation.v1.VersionService/SetVariable"
        | "/wormation.v1.VersionService/GetGitConfig"
        | "/wormation.v1.VersionService/SaveGitConfig"
        | "/wormation.v1.VersionService/StartGitSync"
        | "/wormation.v1.VersionService/GetGitSync"
        | "/wormation.v1.CredentialService/CreateCredential"
        | "/wormation.v1.CredentialService/UpdateCredential"
        | "/wormation.v1.CredentialService/DeleteCredential"
        | "/wormation.v1.CredentialService/TestCredential"
        | "/wormation.v1.CredentialService/BeginOAuth"
        | "/wormation.v1.AssistantService/SaveAssistantSettings" => session && scoped(Scope::Admin),
        "/wormation.v1.FlowService/ListenForWebhook"
        | "/wormation.v1.FlowService/GetWebhookListener"
        | "/wormation.v1.FlowService/CancelWebhookListener"
        | "/wormation.v1.RunService/ListApprovals"
        | "/wormation.v1.RunService/DecideApproval" => session && scoped(Scope::RunsExecute),
        "/wormation.v1.FlowService/GetFlowListViews"
        | "/wormation.v1.FlowService/RememberFlowListView"
        | "/wormation.v1.FlowService/CreateFlowListView"
        | "/wormation.v1.FlowService/UpdateFlowListView"
        | "/wormation.v1.FlowService/DeleteFlowListView" => session && scoped(Scope::FlowsRead),
        "/wormation.v1.AssistantService/GetAssistantSettings"
        | "/wormation.v1.AssistantService/Chat"
        | "/wormation.v1.AssistantService/ApplyProposal" => session && scoped(Scope::FlowsWrite),
        "/wormation.v1.CredentialService/BeginModelList"
        | "/wormation.v1.CredentialService/WatchCredentialJob" => {
            session && scoped(Scope::CredentialsRead)
        }
        "/wormation.v1.CredentialService/BeginDatabaseCatalog"
        | "/wormation.v1.CredentialService/GetDatabaseCatalog" => {
            session && scoped(Scope::CredentialsRead) && scoped(Scope::FlowsWrite)
        }
        "/wormation.v1.FlowService/ListFlows"
        | "/wormation.v1.FlowPackageService/ListPackageReleases"
        | "/wormation.v1.FlowPackageService/ListLibraryPackages"
        | "/wormation.v1.FlowService/ListFlowFolders"
        | "/wormation.v1.FlowService/ListFlowSubflows"
        | "/wormation.v1.FlowService/GetFlow"
        | "/wormation.v1.FlowService/GetFlowTriggers"
        | "/wormation.v1.FlowService/PreviewFlowPurge"
        | "/wormation.v1.FlowService/ListNodeTypes"
        | "/wormation.v1.FlowService/InspectNodePorts"
        | "/wormation.v1.FlowService/ListExpressionFunctions"
        | "/wormation.v1.VersionService/ListVersions"
        | "/wormation.v1.VersionService/CompareVersions"
        | "/wormation.v1.FlowService/PreviewExpression" => scoped(Scope::FlowsRead),
        "/wormation.v1.FlowService/ListPublishedFleet" => {
            scoped(Scope::FlowsRead) && scoped(Scope::RunsRead)
        }
        "/wormation.v1.FlowService/CreateFlow"
        | "/wormation.v1.FlowPackageService/ListPackageDrafts"
        | "/wormation.v1.FlowPackageService/ListLibraryDrafts"
        | "/wormation.v1.FlowPackageService/GetPackageDraft"
        | "/wormation.v1.FlowPackageService/SavePackageDraft"
        | "/wormation.v1.FlowPackageService/AddPackageMembers"
        | "/wormation.v1.FlowPackageService/RemovePackageMember"
        | "/wormation.v1.FlowPackageService/ReviewPackage"
        | "/wormation.v1.FlowPackageService/PublishPackage"
        | "/wormation.v1.FlowPackageService/TestPackageDraft"
        | "/wormation.v1.FlowPackageService/ReviewPackageMemberTest"
        | "/wormation.v1.FlowPackageService/TestPackageMember"
        | "/wormation.v1.FlowPackageService/TestPackageMemberNode"
        | "/wormation.v1.FlowPackageService/SeedPackageDraft"
        | "/wormation.v1.FlowPackageService/ExportPackage"
        | "/wormation.v1.FlowPackageService/PreviewPackageImport"
        | "/wormation.v1.FlowPackageService/InstallPackage"
        | "/wormation.v1.FlowPackageService/DeprecatePackage"
        | "/wormation.v1.FlowPackageService/DeletePackageRelease"
        | "/wormation.v1.FlowService/SaveFlow"
        | "/wormation.v1.FlowService/SaveFlowFolder"
        | "/wormation.v1.FlowService/DeleteFlowFolder"
        | "/wormation.v1.FlowService/MoveFlow"
        | "/wormation.v1.FlowService/MoveFlows"
        | "/wormation.v1.FlowService/UpdateFlowTags"
        | "/wormation.v1.FlowService/DeleteFlow"
        | "/wormation.v1.FlowService/ArchiveFlow"
        | "/wormation.v1.FlowService/RestoreArchivedFlow"
        | "/wormation.v1.VersionService/ListEnvironments"
        | "/wormation.v1.VersionService/ListVariables"
        | "/wormation.v1.VersionService/RestoreVersion"
        | "/wormation.v1.VersionService/PublishFlow"
        | "/wormation.v1.VersionService/SetFlowActive"
        | "/wormation.v1.VersionService/ExportBundle"
        | "/wormation.v1.VersionService/ImportBundle"
        | "/wormation.v1.FlowService/RotateLegacyWebhookSecret" => scoped(Scope::FlowsWrite),
        "/wormation.v1.FlowService/PurgeArchivedFlows" => scoped(Scope::FlowsPurge),
        "/wormation.v1.TableService/ListTables"
        | "/wormation.v1.TableService/GetTable"
        | "/wormation.v1.TableService/ListRows"
        | "/wormation.v1.TableService/ListRowsWithFilterGroup"
        | "/wormation.v1.TableService/ListFilterViews"
        | "/wormation.v1.TableService/GetRow"
        | "/wormation.v1.TableService/ListViews" => scoped(Scope::TablesRead),
        "/wormation.v1.TableService/EditRow"
        | "/wormation.v1.TableService/EditView"
        | "/wormation.v1.TableService/CreateFilterView" => scoped(Scope::TablesWrite),
        "/wormation.v1.TableService/EditTable" => scoped(Scope::TablesManage),
        "/wormation.v1.RunService/GetRun"
        | "/wormation.v1.RunService/ListRuns"
        | "/wormation.v1.RunService/ListExecutions"
        | "/wormation.v1.RunService/ListRunTrace"
        | "/wormation.v1.RunService/ListChildRuns"
        | "/wormation.v1.RunService/ListAgentSteps"
        | "/wormation.v1.RunService/WatchRun"
        | "/wormation.v1.RunService/GetNodeData"
        | "/wormation.v1.RunService/GetNodePin" => scoped(Scope::RunsRead),
        "/wormation.v1.RunService/StartRun"
        | "/wormation.v1.RunService/RetryRun"
        | "/wormation.v1.RunService/ContinueRun"
        | "/wormation.v1.RunService/CancelRun" => scoped(Scope::RunsExecute),
        "/wormation.v1.RunService/DeleteRun" | "/wormation.v1.RunService/DeleteRuns" => {
            scoped(Scope::Admin)
        }
        "/wormation.v1.PluginService/ListPlugins"
        | "/wormation.v1.PluginService/UploadPlugin"
        | "/wormation.v1.PluginService/SetPluginActivation"
        | "/wormation.v1.PluginService/DeletePlugin" => scoped(Scope::Admin),
        "/wormation.v1.CredentialService/ListCredentials"
        | "/wormation.v1.CredentialService/ListCredentialFlows"
        | "/wormation.v1.CredentialService/ListCredentialTypes" => scoped(Scope::CredentialsRead),
        _ => false,
    }
}

pub fn installation_admin(principal: &Principal) -> bool {
    principal.session_user().is_some() && principal.super_admin
}

pub fn bearer_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    let header = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, value) = header.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| value.trim())
        .filter(|value| !value.is_empty())
}

pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

pub fn session_token(headers: &HeaderMap) -> Option<&str> {
    bearer_token(headers).or_else(|| cookie(headers, SESSION_COOKIE))
}

pub fn cookie_value(name: &str, value: &str, seconds: u64, http_only: bool) -> HeaderValue {
    let http_only = if http_only { "; HttpOnly" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Max-Age={seconds}; Secure; SameSite=Lax{http_only}"
    ))
    .expect("generated cookies use safe characters")
}

pub fn browser_cookies(session: &wormation_auth::LoginSession) -> [HeaderValue; 2] {
    let ttl = wormation_auth::SESSION_TTL.as_secs();
    [
        cookie_value(SESSION_COOKIE, &session.token, ttl, true),
        cookie_value(
            CSRF_COOKIE,
            session.csrf.as_deref().expect("browser session"),
            ttl,
            false,
        ),
    ]
}

pub async fn require_auth(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if matches!(
        path,
        "/wormation.v1.AuthService/Login" | "/wormation.v1.TeamService/RedeemInvitation"
    ) {
        if req
            .headers()
            .get("sec-fetch-site")
            .is_some_and(|site| site != "same-origin" && site != "none")
        {
            return Status::permission_denied("sign-in requires a same-origin request").into_http();
        }
        return next.run(req).await;
    }
    if path == "/wormation.v1.SystemService/GetAppearanceDefaults"
        || path.starts_with("/grpc.health.v1.Health/")
    {
        return next.run(req).await;
    }
    let identity = if let Some(token) = bearer_token(req.headers()) {
        wormation_auth::authenticate(&state.pool, token).await
    } else if let Some(token) = cookie(req.headers(), SESSION_COOKIE) {
        let Some(csrf) = req
            .headers()
            .get(CSRF_HEADER)
            .and_then(|header| header.to_str().ok())
        else {
            return Status::permission_denied("CSRF token required").into_http::<Body>();
        };
        wormation_auth::authenticate_cookie(&state.pool, token, csrf).await
    } else {
        return Status::unauthenticated("login required").into_http::<Body>();
    };
    match identity {
        Ok(Some(principal)) => {
            if !permitted(path, &principal) {
                return Status::permission_denied("permission does not allow this operation")
                    .into_http();
            }
            req.extensions_mut().insert(principal);
            next.run(req).await
        }
        Ok(None) => Status::unauthenticated("invalid or expired session").into_http(),
        Err(err) => {
            tracing::error!(%err, "authentication failed");
            Status::internal("authentication failed").into_http()
        }
    }
}

pub fn require_scope<T>(request: &tonic::Request<T>, scope: Scope) -> Result<&Principal, Status> {
    let principal = principal(request)?;
    if !principal.allows(scope) {
        return Err(Status::permission_denied(format!(
            "required scope: {}",
            scope.as_str()
        )));
    }
    Ok(principal)
}

pub fn session_user<T>(request: &tonic::Request<T>) -> Result<Uuid, Status> {
    principal(request)?
        .session_user()
        .ok_or_else(|| Status::permission_denied("sign in as a user to perform this operation"))
}

/// The authenticated caller; set by [`require_auth`].
pub fn principal<T>(request: &tonic::Request<T>) -> Result<&Principal, Status> {
    request
        .extensions()
        .get::<Principal>()
        .ok_or_else(|| Status::unauthenticated("login required"))
}

/// Tenant of the authenticated caller.
pub fn tenant<T>(request: &tonic::Request<T>) -> Result<Uuid, Status> {
    principal(request).map(|p| p.tenant_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wormation_auth::{ApiToken, Role};

    #[test]
    fn archived_workflow_purge_requires_its_own_scope() {
        let archive = "/wormation.v1.FlowService/ArchiveFlow";
        let purge = "/wormation.v1.FlowService/PurgeArchivedFlows";
        let mut principal = Principal {
            user_id: Some(Uuid::new_v4()),
            tenant_id: Uuid::new_v4(),
            email: "editor@example.test".into(),
            display_name: "Editor".into(),
            api_token: None,
            role: Role::Editor,
            super_admin: false,
        };
        assert!(permitted(archive, &principal));
        assert!(!permitted(purge, &principal));
        principal.role = Role::Admin;
        assert!(permitted(purge, &principal));
        principal.api_token = Some(ApiToken {
            id: Uuid::new_v4(),
            scopes: [Scope::Admin, Scope::FlowsWrite].into(),
        });
        assert!(permitted(archive, &principal));
        assert!(!permitted(purge, &principal));
        principal.api_token = Some(ApiToken {
            id: Uuid::new_v4(),
            scopes: [Scope::FlowsPurge].into(),
        });
        assert!(!permitted(archive, &principal));
        assert!(permitted(purge, &principal));
    }

    #[test]
    fn database_catalog_requires_an_editor_session() {
        let paths = [
            "/wormation.v1.CredentialService/BeginDatabaseCatalog",
            "/wormation.v1.CredentialService/GetDatabaseCatalog",
        ];
        let mut principal = Principal {
            user_id: Some(Uuid::new_v4()),
            tenant_id: Uuid::new_v4(),
            email: "editor@example.test".into(),
            display_name: "Editor".into(),
            api_token: None,
            role: Role::Operator,
            super_admin: false,
        };
        assert!(paths.iter().all(|path| !permitted(path, &principal)));
        principal.role = Role::Editor;
        assert!(paths.iter().all(|path| permitted(path, &principal)));
        principal.api_token = Some(ApiToken {
            id: Uuid::new_v4(),
            scopes: [Scope::CredentialsRead, Scope::FlowsWrite].into(),
        });
        assert!(paths.iter().all(|path| !permitted(path, &principal)));
    }

    #[test]
    fn execution_overview_requires_runs_read() {
        let path = "/wormation.v1.RunService/ListExecutions";
        let mut principal = Principal {
            user_id: Some(Uuid::new_v4()),
            tenant_id: Uuid::new_v4(),
            email: "reader@example.test".into(),
            display_name: "Reader".into(),
            api_token: None,
            role: Role::Viewer,
            super_admin: false,
        };
        assert!(!permitted(path, &principal));
        principal.role = Role::Operator;
        assert!(permitted(path, &principal));
        principal.api_token = Some(ApiToken {
            id: Uuid::new_v4(),
            scopes: [Scope::FlowsRead].into(),
        });
        assert!(!permitted(path, &principal));
        principal.api_token = Some(ApiToken {
            id: Uuid::new_v4(),
            scopes: [Scope::RunsRead].into(),
        });
        assert!(permitted(path, &principal));
    }

    #[test]
    fn installation_operations_require_an_installation_admin_session() {
        let paths = [
            "/wormation.v1.TeamService/CreateTenant",
            "/wormation.v1.TeamService/ListInstallationTenants",
            "/wormation.v1.SystemService/GetSystemStatus",
            "/wormation.v1.SystemService/ListDeploymentEnvironment",
            "/wormation.v1.SystemService/ListWorkers",
            "/wormation.v1.SystemService/SetAppearanceDefaults",
            "/wormation.v1.SystemService/SetInstanceLogo",
        ];
        let mut principal = Principal {
            user_id: Some(Uuid::new_v4()),
            tenant_id: Uuid::new_v4(),
            email: "admin@example.test".into(),
            display_name: "Admin".into(),
            api_token: None,
            role: Role::Owner,
            super_admin: false,
        };
        assert!(
            paths.iter().all(|path| !permitted(path, &principal)),
            "tenant owner"
        );
        principal.role = Role::Admin;
        assert!(
            paths.iter().all(|path| !permitted(path, &principal)),
            "tenant admin"
        );
        principal.super_admin = true;
        assert!(
            paths.iter().all(|path| permitted(path, &principal)),
            "installation admin"
        );
        principal.api_token = Some(ApiToken {
            id: Uuid::new_v4(),
            scopes: [Scope::Admin].into(),
        });
        assert!(
            paths.iter().all(|path| !permitted(path, &principal)),
            "delegated token"
        );
    }
}
