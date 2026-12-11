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
pub use rustmation_auth::Principal;
use rustmation_auth::Scope;
use rustmation_db::Uuid;
use tonic::Status;

use crate::AppState;

pub const SESSION_COOKIE: &str = "__Host-rustmation-session";
pub const CSRF_COOKIE: &str = "__Host-rustmation-csrf";
pub const CSRF_HEADER: &str = "x-csrf-token";

fn permitted(path: &str, principal: &Principal) -> bool {
    let session = principal.session_user().is_some();
    let scoped = |scope| principal.allows(scope);
    match path {
        "/rustmation.v1.AuthService/GetCurrentUser" => true,
        "/rustmation.v1.AuthService/Logout"
        | "/rustmation.v1.AuthService/ListApiTokens"
        | "/rustmation.v1.AuthService/IssueApiToken"
        | "/rustmation.v1.AuthService/RevokeApiToken"
        | "/rustmation.v1.TeamService/ListTenants"
        | "/rustmation.v1.TeamService/SwitchTenant"
        | "/rustmation.v1.TeamService/AcceptInvitation" => session,
        "/rustmation.v1.TeamService/CreateTenant"
        | "/rustmation.v1.TeamService/ListInstallationTenants"
        | "/rustmation.v1.SystemService/GetSystemStatus"
        | "/rustmation.v1.SystemService/ListDeploymentEnvironment"
        | "/rustmation.v1.SystemService/ListWorkers"
        | "/rustmation.v1.SystemService/SetAppearanceDefaults"
        | "/rustmation.v1.SystemService/SetInstanceLogo" => installation_admin(principal),
        "/rustmation.v1.TeamService/ListMembers"
        | "/rustmation.v1.TeamService/SetMember"
        | "/rustmation.v1.TeamService/Invite"
        | "/rustmation.v1.TeamService/SetLocalLogin"
        | "/rustmation.v1.TeamService/ListAuditEvents"
        | "/rustmation.v1.WorkflowEndpointService/ListWorkflowEndpoints"
        | "/rustmation.v1.WorkflowEndpointService/InspectWorkflowEndpointTarget"
        | "/rustmation.v1.WorkflowEndpointService/PublishWorkflowEndpoint"
        | "/rustmation.v1.WorkflowEndpointService/UnpublishWorkflowEndpoint"
        | "/rustmation.v1.WorkflowEndpointService/ListWorkflowEndpointTokens"
        | "/rustmation.v1.WorkflowEndpointService/IssueWorkflowEndpointToken"
        | "/rustmation.v1.WorkflowEndpointService/RevokeWorkflowEndpointToken"
        | "/rustmation.v1.VersionService/SetVariable"
        | "/rustmation.v1.VersionService/GetGitConfig"
        | "/rustmation.v1.VersionService/SaveGitConfig"
        | "/rustmation.v1.VersionService/StartGitSync"
        | "/rustmation.v1.VersionService/GetGitSync"
        | "/rustmation.v1.CredentialService/CreateCredential"
        | "/rustmation.v1.CredentialService/UpdateCredential"
        | "/rustmation.v1.CredentialService/DeleteCredential"
        | "/rustmation.v1.CredentialService/TestCredential"
        | "/rustmation.v1.CredentialService/BeginOAuth"
        | "/rustmation.v1.AssistantService/SaveAssistantSettings" => {
            session && scoped(Scope::Admin)
        }
        "/rustmation.v1.FlowService/ListenForWebhook"
        | "/rustmation.v1.FlowService/GetWebhookListener"
        | "/rustmation.v1.FlowService/CancelWebhookListener"
        | "/rustmation.v1.RunService/ListApprovals"
        | "/rustmation.v1.RunService/DecideApproval" => session && scoped(Scope::RunsExecute),
        "/rustmation.v1.FlowService/GetFlowListViews"
        | "/rustmation.v1.FlowService/RememberFlowListView"
        | "/rustmation.v1.FlowService/CreateFlowListView"
        | "/rustmation.v1.FlowService/UpdateFlowListView"
        | "/rustmation.v1.FlowService/DeleteFlowListView" => session && scoped(Scope::FlowsRead),
        "/rustmation.v1.AssistantService/GetAssistantSettings"
        | "/rustmation.v1.AssistantService/Chat"
        | "/rustmation.v1.AssistantService/ApplyProposal" => session && scoped(Scope::FlowsWrite),
        "/rustmation.v1.CredentialService/BeginModelList"
        | "/rustmation.v1.CredentialService/WatchCredentialJob" => {
            session && scoped(Scope::CredentialsRead)
        }
        "/rustmation.v1.CredentialService/BeginDatabaseCatalog"
        | "/rustmation.v1.CredentialService/GetDatabaseCatalog" => {
            session && scoped(Scope::CredentialsRead) && scoped(Scope::FlowsWrite)
        }
        "/rustmation.v1.FlowService/ListFlows"
        | "/rustmation.v1.FlowService/ListFlowFolders"
        | "/rustmation.v1.FlowService/ListFlowSubflows"
        | "/rustmation.v1.FlowService/GetFlow"
        | "/rustmation.v1.FlowService/GetFlowTriggers"
        | "/rustmation.v1.FlowService/ListNodeTypes"
        | "/rustmation.v1.FlowService/InspectNodePorts"
        | "/rustmation.v1.FlowService/ListExpressionFunctions"
        | "/rustmation.v1.VersionService/ListVersions"
        | "/rustmation.v1.VersionService/CompareVersions"
        | "/rustmation.v1.FlowService/PreviewExpression" => scoped(Scope::FlowsRead),
        "/rustmation.v1.FlowService/ListPublishedFleet" => {
            scoped(Scope::FlowsRead) && scoped(Scope::RunsRead)
        }
        "/rustmation.v1.FlowService/CreateFlow"
        | "/rustmation.v1.FlowService/SaveFlow"
        | "/rustmation.v1.FlowService/SaveFlowFolder"
        | "/rustmation.v1.FlowService/DeleteFlowFolder"
        | "/rustmation.v1.FlowService/MoveFlow"
        | "/rustmation.v1.FlowService/UpdateFlowTags"
        | "/rustmation.v1.FlowService/DeleteFlow"
        | "/rustmation.v1.VersionService/ListVariables"
        | "/rustmation.v1.VersionService/RestoreVersion"
        | "/rustmation.v1.VersionService/PublishFlow"
        | "/rustmation.v1.VersionService/SetFlowActive"
        | "/rustmation.v1.VersionService/ExportBundle"
        | "/rustmation.v1.VersionService/ImportBundle"
        | "/rustmation.v1.FlowService/RotateLegacyWebhookSecret" => scoped(Scope::FlowsWrite),
        "/rustmation.v1.RunService/GetRun"
        | "/rustmation.v1.RunService/ListRuns"
        | "/rustmation.v1.RunService/ListExecutions"
        | "/rustmation.v1.RunService/ListRunTrace"
        | "/rustmation.v1.RunService/ListChildRuns"
        | "/rustmation.v1.RunService/ListAgentSteps"
        | "/rustmation.v1.RunService/WatchRun"
        | "/rustmation.v1.RunService/GetNodeData"
        | "/rustmation.v1.RunService/GetNodePin" => scoped(Scope::RunsRead),
        "/rustmation.v1.RunService/StartRun"
        | "/rustmation.v1.RunService/RetryRun"
        | "/rustmation.v1.RunService/CancelRun" => scoped(Scope::RunsExecute),
        "/rustmation.v1.RunService/DeleteRun" | "/rustmation.v1.RunService/DeleteRuns" => {
            scoped(Scope::Admin)
        }
        "/rustmation.v1.PluginService/ListPlugins"
        | "/rustmation.v1.PluginService/UploadPlugin"
        | "/rustmation.v1.PluginService/SetPluginActivation"
        | "/rustmation.v1.PluginService/DeletePlugin" => scoped(Scope::Admin),
        "/rustmation.v1.CredentialService/ListCredentials"
        | "/rustmation.v1.CredentialService/ListCredentialTypes" => scoped(Scope::CredentialsRead),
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

pub fn browser_cookies(session: &rustmation_auth::LoginSession) -> [HeaderValue; 2] {
    let ttl = rustmation_auth::SESSION_TTL.as_secs();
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
        "/rustmation.v1.AuthService/Login" | "/rustmation.v1.TeamService/RedeemInvitation"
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
    if path == "/rustmation.v1.SystemService/GetAppearanceDefaults"
        || path.starts_with("/grpc.health.v1.Health/")
    {
        return next.run(req).await;
    }
    let identity = if let Some(token) = bearer_token(req.headers()) {
        rustmation_auth::authenticate(&state.pool, token).await
    } else if let Some(token) = cookie(req.headers(), SESSION_COOKIE) {
        let Some(csrf) = req
            .headers()
            .get(CSRF_HEADER)
            .and_then(|header| header.to_str().ok())
        else {
            return Status::permission_denied("CSRF token required").into_http::<Body>();
        };
        rustmation_auth::authenticate_cookie(&state.pool, token, csrf).await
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
    use rustmation_auth::{ApiToken, Role};

    #[test]
    fn database_catalog_requires_an_editor_session() {
        let paths = [
            "/rustmation.v1.CredentialService/BeginDatabaseCatalog",
            "/rustmation.v1.CredentialService/GetDatabaseCatalog",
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
        let path = "/rustmation.v1.RunService/ListExecutions";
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
            "/rustmation.v1.TeamService/CreateTenant",
            "/rustmation.v1.TeamService/ListInstallationTenants",
            "/rustmation.v1.SystemService/GetSystemStatus",
            "/rustmation.v1.SystemService/ListDeploymentEnvironment",
            "/rustmation.v1.SystemService/ListWorkers",
            "/rustmation.v1.SystemService/SetAppearanceDefaults",
            "/rustmation.v1.SystemService/SetInstanceLogo",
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
