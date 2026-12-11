use rustmation_auth::{Role, new_token, token_hash};
use rustmation_db::team::{self, Invitee};
use tonic::{Request, Response, Status};

use super::{
    auth::{attach_cookies, user_pb},
    db_err, parse_id,
    pb::{self, team_service_server::TeamService},
};
use crate::{AppState, auth};

pub struct TeamApi(pub AppState);

fn invite_hash(token: &str) -> Result<Vec<u8>, Status> {
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Status::invalid_argument("invalid invitation"));
    }
    Ok(token_hash(token))
}

#[tonic::async_trait]
impl TeamService for TeamApi {
    async fn list_tenants(
        &self,
        req: Request<pb::ListTenantsRequest>,
    ) -> Result<Response<pb::ListTenantsResponse>, Status> {
        let user = auth::session_user(&req)?;
        let tenants = team::memberships(&self.0.pool, user)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::ListTenantsResponse {
            tenants: tenants
                .into_iter()
                .map(|tenant| pb::TenantMembership {
                    id: tenant.id.to_string(),
                    slug: tenant.slug,
                    name: tenant.name,
                    role: tenant.role,
                    local_login: tenant.local_login,
                })
                .collect(),
        }))
    }

    async fn list_installation_tenants(
        &self,
        req: Request<pb::ListInstallationTenantsRequest>,
    ) -> Result<Response<pb::ListInstallationTenantsResponse>, Status> {
        if !auth::installation_admin(auth::principal(&req)?) {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }
        let headers = req.metadata().clone().into_headers();
        let token = auth::session_token(&headers)
            .ok_or_else(|| Status::unauthenticated("login required"))?;
        let tenants = team::installation_tenants(&self.0.pool, &token_hash(token))
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::ListInstallationTenantsResponse {
            tenants: tenants
                .into_iter()
                .map(|tenant| pb::InstallationTenant {
                    id: tenant.id.to_string(),
                    slug: tenant.slug,
                    name: tenant.name,
                    role: tenant.role,
                    can_switch: tenant.can_switch,
                })
                .collect(),
        }))
    }

    async fn switch_tenant(
        &self,
        req: Request<pb::SwitchTenantRequest>,
    ) -> Result<Response<pb::SwitchTenantResponse>, Status> {
        let user = auth::session_user(&req)?;
        let headers = req.metadata().clone().into_headers();
        let token = auth::session_token(&headers)
            .ok_or_else(|| Status::unauthenticated("login required"))?;
        let target = parse_id(&req.get_ref().tenant_id)?;
        if !rustmation_db::sessions::switch(&self.0.pool, &token_hash(token), user, target)
            .await
            .map_err(db_err)?
        {
            return Err(Status::permission_denied(
                "tenant is unavailable for this session",
            ));
        }
        Ok(Response::new(pb::SwitchTenantResponse {}))
    }

    async fn create_tenant(
        &self,
        req: Request<pb::CreateTenantRequest>,
    ) -> Result<Response<pb::CreateTenantResponse>, Status> {
        let owner = auth::session_user(&req)?;
        if !auth::principal(&req)?.super_admin {
            return Err(Status::permission_denied(
                "installation administrator required",
            ));
        }
        let req = req.into_inner();
        let slug = req.slug.trim();
        let name = req.name.trim();
        if slug.is_empty()
            || slug.len() > 63
            || !slug
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            || slug.starts_with('-')
            || slug.ends_with('-')
            || name.is_empty()
            || name.len() > 120
        {
            return Err(Status::invalid_argument(
                "provide a name and a lowercase tenant slug",
            ));
        }
        let tenant = team::create_tenant(&self.0.pool, owner, slug, name)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::already_exists("tenant slug is unavailable"))?;
        Ok(Response::new(pb::CreateTenantResponse {
            tenant_id: tenant.to_string(),
        }))
    }

    async fn list_members(
        &self,
        req: Request<pb::ListMembersRequest>,
    ) -> Result<Response<pb::ListMembersResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let members = team::members(&self.0.pool, tenant).await.map_err(db_err)?;
        Ok(Response::new(pb::ListMembersResponse {
            members: members
                .into_iter()
                .map(|member| pb::TeamMember {
                    id: member.id.to_string(),
                    email: member.email,
                    display_name: member.display_name,
                    role: member.role,
                })
                .collect(),
        }))
    }

    async fn set_member(
        &self,
        req: Request<pb::SetMemberRequest>,
    ) -> Result<Response<pb::SetMemberResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let actor = auth::session_user(&req)?;
        let req = req.into_inner();
        let user = parse_id(&req.user_id)?;
        let role = (!req.role.is_empty())
            .then(|| req.role.parse::<Role>())
            .transpose()
            .map_err(Status::invalid_argument)?;
        if !team::update_member(&self.0.pool, tenant, actor, user, role.map(Role::as_str))
            .await
            .map_err(db_err)?
        {
            return Err(Status::failed_precondition(
                "membership cannot be changed; keep at least one owner",
            ));
        }
        Ok(Response::new(pb::SetMemberResponse {}))
    }

    async fn invite(
        &self,
        req: Request<pb::InviteRequest>,
    ) -> Result<Response<pb::InviteResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let actor = auth::session_user(&req)?;
        let req = req.into_inner();
        let email = req.email.trim();
        let role: Role = req.role.parse().map_err(Status::invalid_argument)?;
        if !email.contains('@')
            || email.len() > 254
            || email.contains(char::is_whitespace)
            || role == Role::Owner
        {
            return Err(Status::invalid_argument(
                "provide an email and an invitation role other than owner",
            ));
        }
        let token = new_token();
        if !team::invite(
            &self.0.pool,
            tenant,
            actor,
            email,
            role.as_str(),
            &token_hash(&token),
        )
        .await
        .map_err(db_err)?
        {
            return Err(Status::permission_denied(
                "cannot invite a member with this role",
            ));
        }
        Ok(Response::new(pb::InviteResponse { token }))
    }

    async fn accept_invitation(
        &self,
        req: Request<pb::AcceptInvitationRequest>,
    ) -> Result<Response<pb::AcceptInvitationResponse>, Status> {
        let actor = auth::session_user(&req)?;
        let hash = invite_hash(&req.get_ref().token)?;
        let (tenant, _) = team::accept(&self.0.pool, &hash, Invitee::Existing(actor))
            .await
            .map_err(db_err)?
            .ok_or_else(|| {
                Status::failed_precondition("invitation is expired or does not match your account")
            })?;
        Ok(Response::new(pb::AcceptInvitationResponse {
            tenant_id: tenant.to_string(),
        }))
    }

    async fn redeem_invitation(
        &self,
        req: Request<pb::RedeemInvitationRequest>,
    ) -> Result<Response<pb::RedeemInvitationResponse>, Status> {
        let req = req.into_inner();
        let hash = invite_hash(&req.token)?;
        let display = req.display_name.trim();
        if req.password.chars().count() < rustmation_auth::MIN_PASSWORD_LEN
            || req.password.len() > 1024
            || display.len() > 120
        {
            return Err(Status::invalid_argument(
                "provide a password of at least eight characters and a short display name",
            ));
        }
        if !team::invitation_exists(&self.0.pool, &hash)
            .await
            .map_err(db_err)?
        {
            return Err(Status::failed_precondition(
                "invitation is expired or unavailable",
            ));
        }
        if !self.0.login_limiter.check(&req.token) {
            return Err(Status::resource_exhausted(
                "too many attempts, try again later",
            ));
        }
        let password =
            tokio::task::spawn_blocking(move || rustmation_auth::hash_password(&req.password))
                .await
                .map_err(|_| Status::internal("password worker stopped"))?
                .map_err(|_| Status::internal("password could not be stored"))?;
        let (tenant, user) = team::accept(
            &self.0.pool,
            &hash,
            Invitee::New {
                display,
                password_hash: &password,
            },
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            Status::failed_precondition(
                "sign in if you already have an account; this tenant may require SSO",
            )
        })?;
        let session = rustmation_auth::open_session(&self.0.pool, user, tenant, true, true)
            .await
            .map_err(|_| Status::internal("could not create session"))?
            .ok_or_else(|| Status::unauthenticated("login unavailable"))?;
        let mut response = Response::new(pb::RedeemInvitationResponse {
            user: Some(user_pb(&session.principal)),
        });
        attach_cookies(&mut response, &session);
        Ok(response)
    }

    async fn set_local_login(
        &self,
        req: Request<pb::SetLocalLoginRequest>,
    ) -> Result<Response<pb::SetLocalLoginResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let actor = auth::session_user(&req)?;
        if !req.get_ref().enabled
            && self
                .0
                .oidc
                .as_ref()
                .is_none_or(|provider| provider.tenant != tenant)
        {
            return Err(Status::failed_precondition(
                "configure OIDC for this tenant first",
            ));
        }
        let issuer = self.0.oidc.as_ref().map(|provider| provider.issuer());
        if !team::set_local_login(&self.0.pool, tenant, actor, req.get_ref().enabled, issuer)
            .await
            .map_err(db_err)?
        {
            return Err(Status::permission_denied(
                "tenant owner required; use an SSO-linked owner account to disable password sign-in",
            ));
        }
        Ok(Response::new(pb::SetLocalLoginResponse {}))
    }

    async fn list_audit_events(
        &self,
        req: Request<pb::ListAuditEventsRequest>,
    ) -> Result<Response<pb::ListAuditEventsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req.into_inner();
        let events = team::audit_page(
            &self.0.pool,
            tenant,
            i64::from(input.offset),
            i64::from(input.limit.clamp(1, 200)),
        )
        .await
        .map_err(db_err)?;
        Ok(Response::new(pb::ListAuditEventsResponse {
            events: events
                .into_iter()
                .map(|event| pb::AuditEvent {
                    id: event.id.to_string(),
                    actor_id: event.actor_id.map(|id| id.to_string()).unwrap_or_default(),
                    action: event.action,
                    target_id: event.target_id.map(|id| id.to_string()).unwrap_or_default(),
                    created_at: event.created_at.to_rfc3339(),
                    details_json: event.details.0.to_string(),
                })
                .collect(),
        }))
    }
}
