use rustmation_auth::{Principal, Scope, api_tokens};
use tonic::{Request, Response, Status};

use super::pb::{self, auth_service_server::AuthService};
use crate::{AppState, auth};

pub struct AuthApi {
    state: AppState,
}

impl AuthApi {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

pub fn user_pb(p: &Principal) -> pb::User {
    pb::User {
        id: p.user_id.map(|id| id.to_string()).unwrap_or_default(),
        email: p.email.clone(),
        display_name: p.display_name.clone(),
        tenant_id: p.tenant_id.to_string(),
        role: p.role.as_str().into(),
        super_admin: p.super_admin,
    }
}

pub fn attach_cookies<T>(response: &mut Response<T>, session: &rustmation_auth::LoginSession) {
    for cookie in auth::browser_cookies(session) {
        response.metadata_mut().append(
            "set-cookie",
            cookie
                .to_str()
                .expect("cookie is ASCII")
                .parse()
                .expect("cookie metadata"),
        );
    }
}

fn token_pb(token: rustmation_db::api_tokens::Metadata) -> pb::ApiToken {
    pb::ApiToken {
        id: token.id.to_string(),
        name: token.name,
        service: token.user_id.is_none(),
        scopes: token.scopes,
        expires_at: super::convert::time(token.expires_at),
        last_used_at: super::convert::time(token.last_used_at),
        created_at: token.created_at.to_rfc3339(),
    }
}

fn auth_err(err: rustmation_auth::AuthError) -> Status {
    use rustmation_auth::AuthError;
    match err {
        AuthError::InvalidApiToken | AuthError::InvalidScope(_) => {
            return Status::invalid_argument(err.to_string());
        }
        AuthError::TokenPermission => return Status::permission_denied(err.to_string()),
        _ => {}
    }
    tracing::error!(%err, "auth error");
    Status::internal("authentication failed")
}

#[tonic::async_trait]
impl AuthService for AuthApi {
    async fn login(
        &self,
        req: Request<pb::LoginRequest>,
    ) -> Result<Response<pb::LoginResponse>, Status> {
        let req = req.into_inner();
        let key = req.email.trim().to_lowercase();
        if !self.state.login_limiter.check(&key) {
            return Err(Status::resource_exhausted(
                "too many login attempts, try again in a few minutes",
            ));
        }
        match rustmation_auth::local_login(
            &self.state.pool,
            &req.email,
            &req.password,
            req.browser_session,
        )
        .await
        .map_err(auth_err)?
        {
            Some(session) => {
                self.state.login_limiter.reset(&key);
                let mut response = Response::new(pb::LoginResponse {
                    token: if req.browser_session {
                        String::new()
                    } else {
                        session.token.clone()
                    },
                    user: Some(user_pb(&session.principal)),
                });
                if req.browser_session {
                    attach_cookies(&mut response, &session);
                }
                Ok(response)
            }
            None => Err(Status::unauthenticated("invalid email or password")),
        }
    }

    async fn logout(
        &self,
        req: Request<pb::LogoutRequest>,
    ) -> Result<Response<pb::LogoutResponse>, Status> {
        auth::principal(&req)?;
        let headers = req.metadata().clone().into_headers();
        if let Some(token) = auth::session_token(&headers) {
            rustmation_auth::logout(&self.state.pool, token)
                .await
                .map_err(auth_err)?;
        }
        let mut response = Response::new(pb::LogoutResponse {});
        for (name, http_only) in [(auth::SESSION_COOKIE, true), (auth::CSRF_COOKIE, false)] {
            let cookie = auth::cookie_value(name, "", 0, http_only);
            response.metadata_mut().append(
                "set-cookie",
                cookie
                    .to_str()
                    .expect("ASCII cookie")
                    .parse()
                    .expect("cookie metadata"),
            );
        }
        Ok(response)
    }

    async fn get_current_user(
        &self,
        req: Request<pb::GetCurrentUserRequest>,
    ) -> Result<Response<pb::GetCurrentUserResponse>, Status> {
        Ok(Response::new(pb::GetCurrentUserResponse {
            user: Some(user_pb(auth::principal(&req)?)),
        }))
    }

    async fn list_api_tokens(
        &self,
        req: Request<pb::ListApiTokensRequest>,
    ) -> Result<Response<pb::ListApiTokensResponse>, Status> {
        let caller = auth::principal(&req)?;
        let user = auth::session_user(&req)?;
        let service = caller.allows(Scope::Admin);
        let tokens =
            rustmation_db::api_tokens::list(&self.state.pool, caller.tenant_id, user, service)
                .await
                .map_err(super::db_err)?;
        Ok(Response::new(pb::ListApiTokensResponse {
            tokens: tokens.into_iter().map(token_pb).collect(),
            available_scopes: Scope::ALL
                .into_iter()
                .filter(|scope| caller.allows(*scope))
                .map(|scope| scope.as_str().into())
                .collect(),
            can_issue_service_tokens: service,
        }))
    }

    async fn issue_api_token(
        &self,
        req: Request<pb::IssueApiTokenRequest>,
    ) -> Result<Response<pb::IssueApiTokenResponse>, Status> {
        let caller = auth::principal(&req)?;
        let token = req.get_ref();
        let scopes = token
            .scopes
            .iter()
            .map(|value| value.parse::<Scope>())
            .collect::<Result<_, _>>()
            .map_err(auth_err)?;
        let expires_at = if token.expires_at.is_empty() {
            None
        } else {
            Some(
                chrono::DateTime::parse_from_rfc3339(&token.expires_at)
                    .map_err(|_| Status::invalid_argument("expiry must be an RFC 3339 timestamp"))?
                    .to_utc(),
            )
        };
        let (secret, record) = api_tokens::issue(
            &self.state.pool,
            caller,
            &token.name,
            token.service,
            scopes,
            expires_at,
        )
        .await
        .map_err(auth_err)?;
        super::audit(&self.state.pool, caller, "token.issue", Some(record.id)).await;
        Ok(Response::new(pb::IssueApiTokenResponse {
            metadata: Some(token_pb(record)),
            token: secret,
        }))
    }

    async fn revoke_api_token(
        &self,
        req: Request<pb::RevokeApiTokenRequest>,
    ) -> Result<Response<pb::RevokeApiTokenResponse>, Status> {
        let caller = auth::principal(&req)?;
        let user = auth::session_user(&req)?;
        let id = super::parse_id(&req.get_ref().id)?;
        if !rustmation_db::api_tokens::revoke(
            &self.state.pool,
            caller.tenant_id,
            user,
            caller.allows(Scope::Admin),
            id,
        )
        .await
        .map_err(super::db_err)?
        {
            return Err(Status::not_found("API token not found"));
        }
        Ok(Response::new(pb::RevokeApiTokenResponse {}))
    }
}
