use std::{collections::BTreeMap, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::DateTime;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};
use wormation_app::{credential_inventory, database_catalog};
use wormation_auth::Scope;
use wormation_credentials::{Address, Error, SealKey, SecretFields, descriptor, oauth};
use wormation_db::{Uuid, credential_jobs, credentials};

use super::{
    app_err, db_err, parse_id,
    pb::{self, credential_service_server::CredentialService},
};
use crate::{AppState, auth};

const DIFFERENT_CREDENTIAL_KEY: &str = "This credential was saved under a different encryption key. Restore the original key or re-enter the secrets in Credentials.";

pub struct CredentialApi {
    state: AppState,
}

impl CredentialApi {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }

    fn key(&self) -> Result<&SealKey, Status> {
        self.state.credential_key.as_deref().ok_or_else(|| {
            Status::failed_precondition("the credential encryption public key is not configured")
        })
    }

    fn check_key(&self, credential: &credentials::Metadata) -> Result<(), Status> {
        if self
            .state
            .credential_key
            .as_deref()
            .is_some_and(|key| credential.has_sealed_fields && credential.key_id != key.id())
        {
            return Err(Status::failed_precondition(DIFFERENT_CREDENTIAL_KEY));
        }
        Ok(())
    }
}

#[tonic::async_trait]
impl CredentialService for CredentialApi {
    async fn list_credential_types(
        &self,
        req: Request<pb::ListCredentialTypesRequest>,
    ) -> Result<Response<pb::ListCredentialTypesResponse>, Status> {
        auth::principal(&req)?;
        let types = descriptor::TYPES
            .iter()
            .map(|kind| pb::CredentialType {
                r#type: kind.id.into(),
                display_name: kind.label.into(),
                testable: kind.testable(),
                supports_external_fields: kind.allows_external_fields(),
                fields: kind
                    .fields
                    .iter()
                    .map(|field| pb::CredentialField {
                        name: field.name.into(),
                        label: field.label.into(),
                        secret: field.secret,
                        required: field.required,
                    })
                    .collect(),
            })
            .collect();
        Ok(Response::new(pb::ListCredentialTypesResponse { types }))
    }

    async fn list_credentials(
        &self,
        req: Request<pb::ListCredentialsRequest>,
    ) -> Result<Response<pb::ListCredentialsResponse>, Status> {
        let principal = auth::principal(&req)?;
        let tenant = principal.tenant_id;
        let include_usage = req.get_ref().include_usage;
        if include_usage {
            require_flow_usage(principal)?;
        }
        let rows = credentials::list(&self.state.pool, tenant)
            .await
            .map_err(db_err)?;
        let counts = credential_inventory::flow_counts(
            &self.state.pool,
            tenant,
            include_usage,
            rows.iter().map(|row| row.id),
        )
        .await
        .map_err(app_err)?;
        let key_id = self.state.credential_key.as_deref().map(SealKey::id);
        Ok(Response::new(pb::ListCredentialsResponse {
            credentials: rows
                .into_iter()
                .map(|row| {
                    let flow_count = counts
                        .as_ref()
                        .map(|counts| counts.get(&row.id).copied().unwrap_or_default() as u64);
                    pb::Credential {
                        flow_count,
                        ..to_pb(row, key_id.as_deref())
                    }
                })
                .collect(),
        }))
    }

    async fn list_credential_flows(
        &self,
        req: Request<pb::ListCredentialFlowsRequest>,
    ) -> Result<Response<pb::ListCredentialFlowsResponse>, Status> {
        let principal = auth::principal(&req)?;
        require_flow_usage(principal)?;
        let tenant = principal.tenant_id;
        let req = req.into_inner();
        let page = credential_inventory::list_flows(
            &self.state.pool,
            tenant,
            parse_id(&req.credential_id)?,
            req.offset,
            req.limit,
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::ListCredentialFlowsResponse {
            flows: page
                .flows
                .into_iter()
                .map(|flow| pb::CredentialFlowReference {
                    id: flow.id.to_string(),
                    name: flow.name,
                    draft: flow.draft,
                    published: flow.published,
                    active: flow.active,
                    archived: flow.archived,
                    package_name: flow.package_name.unwrap_or_default(),
                    package_version: flow.package_version.unwrap_or_default(),
                    package_test: flow.package_test,
                })
                .collect(),
            flow_count: page.flow_count,
            next_offset: page.next_offset,
        }))
    }

    async fn create_credential(
        &self,
        req: Request<pb::CreateCredentialRequest>,
    ) -> Result<Response<pb::CreateCredentialResponse>, Status> {
        let principal = auth::principal(&req)?.clone();
        let address = Address {
            tenant: principal.tenant_id,
            credential: Uuid::new_v4(),
        };
        let owner = auth::session_user(&req)?;
        let req = req.into_inner();
        let name = validate_name(&req.name)?;
        if name.is_empty() {
            return Err(Status::invalid_argument("credential name is required"));
        }
        let kind = descriptor::by_id(&req.r#type)
            .ok_or_else(|| Status::invalid_argument("unknown credential type"))?;
        let key = self.key()?;
        let key_id = key.id();
        let references = req.external_fields.into_iter().collect();
        let (public_meta, secrets) = kind
            .split_with_external(req.fields.into_iter().collect(), true, &references)
            .map_err(invalid_field)?;
        let verifier = inbound_verifier(kind, &secrets, &public_meta).await?;
        let sealed_fields = key
            .seal_fields(address, &secrets)
            .map_err(|_| Status::internal("credential encryption failed"))?;
        let credential = credentials::create_with_sources(
            &self.state.pool,
            credentials::Create {
                address,
                owner,
                name,
                kind: kind.id,
                key_id: &key_id,
                sealed_fields: &sealed_fields,
                public_meta: &public_meta,
                inbound_verifier: verifier.as_deref(),
            },
            &references,
        )
        .await
        .map_err(db_err)?;
        super::audit(
            &self.state.pool,
            &principal,
            "credential.create",
            Some(address.credential),
        )
        .await;
        Ok(Response::new(pb::CreateCredentialResponse {
            credential: Some(to_pb(credential, Some(&key_id))),
        }))
    }

    async fn update_credential(
        &self,
        req: Request<pb::UpdateCredentialRequest>,
    ) -> Result<Response<pb::UpdateCredentialResponse>, Status> {
        let principal = auth::principal(&req)?.clone();
        let address = Address {
            tenant: principal.tenant_id,
            credential: parse_id(&req.get_ref().id)?,
        };
        let req = req.into_inner();
        let pool = &self.state.pool;
        let current = credentials::get(pool, address)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("credential not found"))?;
        let kind = descriptor::by_id(&current.kind)
            .ok_or_else(|| Status::failed_precondition("credential type is unavailable"))?;
        let name = validate_name(&req.name)?;
        let key = self.key()?;
        let key_id = key.id();
        let references = req.external_fields.into_iter().collect();
        let (mut public_meta, secrets) = kind
            .split_with_external(req.fields.into_iter().collect(), false, &references)
            .map_err(invalid_field)?;
        if let Some(expected) = req.replace_secrets_at {
            if !req.name.is_empty() || !public_meta.is_empty() || !references.is_empty() {
                return Err(Status::invalid_argument(
                    "only secret fields can be supplied when replacing secrets",
                ));
            }
            let expected = DateTime::parse_from_rfc3339(&expected)
                .map_err(|_| Status::invalid_argument("invalid credential update timestamp"))?
                .to_utc();
            if current.key_id == key_id || current.updated_at != expected {
                return Err(Status::failed_precondition(
                    "credential changed or no longer needs secret replacement; reload Credentials",
                ));
            }
            for field in kind
                .fields
                .iter()
                .filter(|field| field.secret && field.required)
            {
                if secrets.get(field.name).is_none()
                    && !current.external_fields.0.contains_key(field.name)
                {
                    return Err(invalid_field(Error::RequiredField(field.name)));
                }
            }
            let verifier = inbound_verifier(kind, &secrets, &public_meta).await?;
            let sealed = key
                .seal_fields(address, &secrets)
                .map_err(|_| Status::internal("credential encryption failed"))?;
            let updated = credentials::replace_secrets(
                pool,
                address,
                expected,
                &key_id,
                &sealed,
                verifier.as_deref(),
            )
            .await
            .map_err(db_err)?
            .ok_or_else(|| {
                Status::failed_precondition("credential changed; reload Credentials and try again")
            })?;
            super::audit(
                pool,
                &principal,
                "credential.replace_secrets",
                Some(address.credential),
            )
            .await;
            return Ok(Response::new(pb::UpdateCredentialResponse {
                credential: Some(to_pb(updated, Some(&key_id))),
            }));
        }
        let verifier = inbound_verifier(kind, &secrets, &public_meta).await?;
        for field in [
            "origin",
            "baseUrl",
            "authorizationUrl",
            "tokenUrl",
            "clientId",
            "scope",
            "host",
            "port",
            "database",
            "tls",
            "bucket",
            "fingerprint",
        ] {
            if let Some(new) = public_meta.get(field)
                && new != current.public_meta.0.get(field).map_or("", String::as_str)
            {
                return Err(Status::invalid_argument(
                    "create a new credential to change its destination",
                ));
            }
        }
        // An SFTP test may have pinned a key since we read the credential.
        public_meta.remove("fingerprint");
        let sealed_fields = key
            .seal_fields(address, &secrets)
            .map_err(|_| Status::internal("credential encryption failed"))?;
        if !sealed_fields.is_empty() && current.has_sealed_fields && current.key_id != key_id {
            return Err(Status::failed_precondition(DIFFERENT_CREDENTIAL_KEY));
        }
        let updated = credentials::update_sources(
            pool,
            address,
            credentials::Changes {
                name,
                key_id: &key_id,
                fields: &sealed_fields,
                public: &public_meta,
                inbound_verifier: verifier.as_deref(),
                references: &references,
            },
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            Status::failed_precondition("credential was deleted or requires key rotation")
        })?;
        super::audit(
            pool,
            &principal,
            "credential.update",
            Some(address.credential),
        )
        .await;
        Ok(Response::new(pb::UpdateCredentialResponse {
            credential: Some(to_pb(updated, Some(&key_id))),
        }))
    }

    async fn delete_credential(
        &self,
        req: Request<pb::DeleteCredentialRequest>,
    ) -> Result<Response<pb::DeleteCredentialResponse>, Status> {
        let principal = auth::principal(&req)?;
        let address = Address {
            tenant: principal.tenant_id,
            credential: parse_id(&req.get_ref().id)?,
        };
        match credentials::delete(&self.state.pool, address, req.get_ref().force)
            .await
            .map_err(db_err)?
        {
            credentials::Delete::Deleted => {
                super::audit(
                    &self.state.pool,
                    principal,
                    "credential.delete",
                    Some(address.credential),
                )
                .await;
                Ok(Response::new(pb::DeleteCredentialResponse {}))
            }
            credentials::Delete::Referenced => Err(Status::failed_precondition(
                "a saved flow uses this credential",
            )),
            credentials::Delete::NotFound => Err(Status::not_found("credential not found")),
        }
    }

    async fn test_credential(
        &self,
        req: Request<pb::TestCredentialRequest>,
    ) -> Result<Response<pb::TestCredentialResponse>, Status> {
        let principal = auth::principal(&req)?;
        let request = req.get_ref();
        let address = Address {
            tenant: principal.tenant_id,
            credential: parse_id(&request.id)?,
        };
        let pool = &self.state.pool;
        let current = credentials::get(pool, address)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("credential not found"))?;
        if !descriptor::by_id(&current.kind).is_some_and(|kind| kind.testable()) {
            return Err(Status::failed_precondition(
                "this credential type has no connection test",
            ));
        }
        self.check_key(&current)?;
        let id = Uuid::new_v4();
        if let Some(approval) = &request.sftp_host_key_approval {
            let discovery = parse_id(&approval.job_id)?;
            let approved = credential_jobs::approve_sftp_host_key(
                pool,
                address,
                discovery,
                &approval.fingerprint,
                id,
            )
            .await
            .map_err(db_err)?;
            if !approved {
                return Err(Status::failed_precondition(
                    "This SFTP host key is no longer awaiting approval. Run a new connection test.",
                ));
            }
            super::audit(
                pool,
                principal,
                "credential.sftp_host_key_approved",
                Some(address.credential),
            )
            .await;
            return Ok(Response::new(pb::TestCredentialResponse {
                job_id: id.to_string(),
            }));
        }
        credential_jobs::test(pool, address, id)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::TestCredentialResponse {
            job_id: id.to_string(),
        }))
    }

    async fn begin_o_auth(
        &self,
        req: Request<pb::BeginOAuthRequest>,
    ) -> Result<Response<pb::BeginOAuthResponse>, Status> {
        let address = Address {
            tenant: auth::tenant(&req)?,
            credential: parse_id(&req.get_ref().id)?,
        };
        let pool = &self.state.pool;
        let metadata = credentials::get(pool, address)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("credential not found"))?;
        if metadata.kind != oauth::AUTHORIZATION_CODE {
            return Err(Status::failed_precondition(
                "the credential does not use authorization code",
            ));
        }
        self.check_key(&metadata)?;
        let redirect = self.state.oauth_redirect.as_ref().ok_or_else(|| {
            Status::failed_precondition("WORMATION_PUBLIC_BASE_URL is not configured")
        })?;
        let key = self.key()?;
        let public = &metadata.public_meta.0;
        let mut provider = public
            .get("authorizationUrl")
            .and_then(|value| url::Url::parse(value).ok())
            .ok_or_else(|| {
                Status::failed_precondition("the credential has no authorization URL")
            })?;
        let client_id = public
            .get("clientId")
            .ok_or_else(|| Status::failed_precondition("the credential has no client ID"))?;
        let state = hex::encode(rand::random::<[u8; 32]>());
        let verifier = hex::encode(rand::random::<[u8; 32]>());
        let digest = Sha256::digest(state.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        provider.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", client_id),
            ("redirect_uri", redirect.as_str()),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        if let Some(scope) = public.get("scope").filter(|value| !value.is_empty()) {
            provider.query_pairs_mut().append_pair("scope", scope);
        }
        let id = Uuid::new_v4();
        let fields = SecretFields::from_strings(BTreeMap::from([("verifier".into(), verifier)]));
        let payload = key
            .seal_fields(
                Address {
                    tenant: address.tenant,
                    credential: id,
                },
                &fields,
            )
            .map_err(|_| Status::internal("credential encryption failed"))?;
        credential_jobs::begin_oauth(pool, address, id, &digest, redirect.as_str(), &payload)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::BeginOAuthResponse {
            authorization_url: provider.into(),
            job_id: id.to_string(),
        }))
    }

    type WatchCredentialJobStream = ReceiverStream<Result<pb::WatchCredentialJobResponse, Status>>;

    async fn begin_database_catalog(
        &self,
        req: Request<pb::BeginDatabaseCatalogRequest>,
    ) -> Result<Response<pb::BeginDatabaseCatalogResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req.into_inner();
        let credential = parse_id(&input.credential_id)?;
        let current = credentials::get(&self.state.pool, Address { tenant, credential })
            .await
            .map_err(db_err)?
            .filter(|row| matches!(row.kind.as_str(), "postgres" | "mysql"))
            .ok_or_else(|| Status::not_found("database credential not found"))?;
        self.check_key(&current)?;
        let request = database_catalog::Request {
            namespace: input.namespace,
            relation: input.relation,
            search: input.search,
            offset: input.offset,
            limit: input.limit.unwrap_or(50),
        };
        let id = database_catalog::begin(&self.state.pool, tenant, credential, &request)
            .await
            .map_err(app_err)?;
        Ok(Response::new(pb::BeginDatabaseCatalogResponse {
            job_id: id.to_string(),
        }))
    }

    async fn get_database_catalog(
        &self,
        req: Request<pb::GetDatabaseCatalogRequest>,
    ) -> Result<Response<pb::GetDatabaseCatalogResponse>, Status> {
        let job = database_catalog::get(
            &self.state.pool,
            auth::tenant(&req)?,
            parse_id(&req.get_ref().job_id)?,
        )
        .await
        .map_err(app_err)?;
        let (names, next_offset) = job
            .page
            .map(|page| (page.0.names, page.0.next_offset))
            .unwrap_or_default();
        Ok(Response::new(pb::GetDatabaseCatalogResponse {
            status: job.status,
            error: job.error.unwrap_or_default(),
            names,
            next_offset,
        }))
    }

    async fn begin_model_list(
        &self,
        req: Request<pb::BeginModelListRequest>,
    ) -> Result<Response<pb::BeginModelListResponse>, Status> {
        let purpose = match pb::ModelListPurpose::try_from(req.get_ref().purpose) {
            Ok(pb::ModelListPurpose::Unspecified) => None,
            Ok(pb::ModelListPurpose::Chat) => Some(wormation_ai::ModelPurpose::Chat),
            Ok(pb::ModelListPurpose::Embedding) => Some(wormation_ai::ModelPurpose::Embedding),
            Err(_) => return Err(Status::invalid_argument("invalid model list purpose")),
        };
        let address = Address {
            tenant: auth::tenant(&req)?,
            credential: parse_id(&req.get_ref().id)?,
        };
        let current = credentials::get(&self.state.pool, address)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("credential not found"))?;
        let (allowed, message) = if purpose == Some(wormation_ai::ModelPurpose::Embedding) {
            (
                wormation_ai::EMBEDDING_CREDENTIALS,
                "select a credential that supports embeddings",
            )
        } else {
            (
                wormation_ai::CHAT_CREDENTIALS,
                "select an AI provider credential",
            )
        };
        if !allowed.contains(&current.kind.as_str()) {
            return Err(Status::invalid_argument(message));
        }
        self.check_key(&current)?;
        let id = Uuid::new_v4();
        credential_jobs::models(&self.state.pool, address, id, purpose)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::BeginModelListResponse {
            job_id: id.to_string(),
        }))
    }

    async fn watch_credential_job(
        &self,
        req: Request<pb::WatchCredentialJobRequest>,
    ) -> Result<Response<Self::WatchCredentialJobStream>, Status> {
        let tenant = auth::tenant(&req)?;
        let id = parse_id(&req.get_ref().job_id)?;
        let pool = self.state.pool.clone();
        let first = credential_jobs::status(&pool, tenant, id)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("credential operation not found"))?;
        let (send, receive) = mpsc::channel(4);
        tokio::spawn(async move {
            let mut current = first;
            let mut last = String::new();
            loop {
                if last != current.status {
                    last.clone_from(&current.status);
                    let job = pb::CredentialJob {
                        id: id.to_string(),
                        status: current.status,
                        error: current.error.unwrap_or_default(),
                        models: current.models,
                        sftp_host_key_fingerprint: current.sftp_host_key_fingerprint,
                    };
                    if send
                        .send(Ok(pb::WatchCredentialJobResponse { job: Some(job) }))
                        .await
                        .is_err()
                        || matches!(last.as_str(), "succeeded" | "failed")
                    {
                        break;
                    }
                }
                tokio::select! {
                    _ = send.closed() => break,
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                }
                current = match credential_jobs::status(&pool, tenant, id).await {
                    Ok(Some(current)) => current,
                    Ok(None) => {
                        let _ = send
                            .send(Err(Status::not_found(
                                "credential operation no longer exists",
                            )))
                            .await;
                        break;
                    }
                    Err(err) => {
                        let _ = send.send(Err(db_err(err))).await;
                        break;
                    }
                };
            }
        });
        Ok(Response::new(ReceiverStream::new(receive)))
    }
}

async fn inbound_verifier(
    kind: &descriptor::CredentialType,
    secrets: &SecretFields,
    public: &credentials::PublicMeta,
) -> Result<Option<String>, Status> {
    if kind.id == "webhookHeader"
        && let Some(name) = public.get("header")
        && axum::http::HeaderName::from_bytes(name.as_bytes()).is_err()
    {
        return Err(Status::invalid_argument("invalid webhook header name"));
    }
    let Some(value) = kind.inbound_secret().and_then(|field| secrets.get(field)) else {
        return Ok(None);
    };
    if value.len() < 12 {
        return Err(Status::invalid_argument(
            "webhook secrets must be at least 12 bytes",
        ));
    }
    let value = zeroize::Zeroizing::new(value.to_owned());
    let hash = tokio::task::spawn_blocking(move || wormation_auth::hash_password(&value))
        .await
        .map_err(|_| Status::internal("hashing the webhook secret failed"))?
        .map_err(|_| Status::internal("hashing the webhook secret failed"))?;
    Ok(Some(hash))
}

fn validate_name(value: &str) -> Result<&str, Status> {
    let name = value.trim();
    if name.chars().count() > 200 {
        return Err(Status::invalid_argument(
            "credential name exceeds 200 characters",
        ));
    }
    Ok(name)
}

fn invalid_field(err: Error) -> Status {
    Status::invalid_argument(err.to_string())
}

fn require_flow_usage(principal: &auth::Principal) -> Result<(), Status> {
    if principal.allows(Scope::FlowsRead) && principal.allows(Scope::FlowsWrite) {
        Ok(())
    } else {
        Err(Status::permission_denied(
            "credential flow usage requires flows:read and flows:write",
        ))
    }
}

fn to_pb(row: credentials::Metadata, key_id: Option<&str>) -> pb::Credential {
    use credential_inventory::SecretStorage;
    let storage =
        SecretStorage::from_sources(row.has_sealed_fields, !row.external_fields.0.is_empty());
    pb::Credential {
        id: row.id.to_string(),
        name: row.name,
        r#type: row.kind,
        public_meta: row.public_meta.0.into_iter().collect(),
        created_at: row.created_at.to_rfc3339(),
        updated_at: row.updated_at.to_rfc3339(),
        encryption_key_mismatch: row.has_sealed_fields
            && key_id.is_some_and(|key_id| row.key_id != key_id),
        external_fields: row.external_fields.0.into_iter().collect(),
        secret_storage: match storage {
            SecretStorage::Local => pb::CredentialSecretStorage::Local,
            SecretStorage::External => pb::CredentialSecretStorage::External,
            SecretStorage::Mixed => pb::CredentialSecretStorage::Mixed,
            SecretStorage::None => pb::CredentialSecretStorage::None,
        }
        .into(),
        flow_count: None,
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Arc};

    use wormation_credentials::OpenKey;
    use wormation_db::{DEFAULT_TENANT_ID, PgPool, users};

    use super::*;

    #[sqlx::test(migrator = "wormation_db::MIGRATOR")]
    #[ignore = "needs Postgres (just test-db)"]
    async fn recover_credential_saved_under_another_key(pool: PgPool) {
        let tenant_id = DEFAULT_TENANT_ID;
        let user = users::create(&pool, tenant_id, "admin@example.invalid", "Admin", "unused")
            .await
            .unwrap();
        let principal = auth::Principal {
            user_id: Some(user.id),
            tenant_id,
            email: "admin@example.invalid".into(),
            display_name: "Admin".into(),
            api_token: None,
            role: wormation_auth::Role::Admin,
            super_admin: false,
        };
        fn request<T>(message: T, principal: &auth::Principal) -> Request<T> {
            let mut req = Request::new(message);
            req.extensions_mut().insert(principal.clone());
            req
        }

        let address = Address {
            tenant: tenant_id,
            credential: Uuid::new_v4(),
        };
        let old_key = OpenKey::generate().public();
        let key = OpenKey::generate();
        let old_fields = SecretFields::from_strings(BTreeMap::from([
            ("password".into(), "old-password".into()),
            ("obsolete".into(), "must not survive".into()),
        ]));
        let public_meta = BTreeMap::from([
            ("host".into(), "postgres.example.invalid".into()),
            ("database".into(), "datasets".into()),
            ("username".into(), "test".into()),
        ]);
        let saved = credentials::create(
            &pool,
            credentials::Create {
                address,
                owner: user.id,
                name: "Datasets",
                kind: "postgres",
                key_id: &old_key.id(),
                sealed_fields: &old_key.seal_fields(address, &old_fields).unwrap(),
                public_meta: &public_meta,
                inbound_verifier: None,
            },
        )
        .await
        .unwrap();
        let api = CredentialApi::new(AppState {
            pool: pool.clone(),
            registry: wormation_nodes::Registry::with_builtins(&Default::default()),
            plugins: Default::default(),
            events: wormation_app::events::RunEvents::start(pool.clone()),
            login_limiter: Arc::new(wormation_auth::RateLimiter::new(
                10,
                Duration::from_secs(60),
            )),
            credential_key: Some(Arc::new(key.public())),
            oauth_redirect: None,
            oidc: None,
            public_url: None,
            webhook_max_body_bytes: 1024,
            editor_trace_detail: false,
            webhook_auth_slots: Arc::new(tokio::sync::Semaphore::new(1)),
            node_preview_slots: Arc::new(tokio::sync::Semaphore::new(1)),
        });
        let listed = api
            .list_credentials(request(pb::ListCredentialsRequest::default(), &principal))
            .await
            .unwrap()
            .into_inner();
        assert!(listed.credentials[0].encryption_key_mismatch);
        assert_eq!(
            listed.credentials[0].secret_storage(),
            pb::CredentialSecretStorage::Local
        );
        assert_eq!(listed.credentials[0].flow_count, None);
        let test = || {
            request(
                pb::TestCredentialRequest {
                    id: address.credential.to_string(),
                    ..Default::default()
                },
                &principal,
            )
        };
        assert_eq!(
            api.test_credential(test()).await.unwrap_err().message(),
            DIFFERENT_CREDENTIAL_KEY
        );
        assert!(credential_jobs::claim(&pool).await.unwrap().is_none());

        let replace = |fields: HashMap<String, String>, version| {
            request(
                pb::UpdateCredentialRequest {
                    id: address.credential.to_string(),
                    fields,
                    replace_secrets_at: Some(version),
                    ..Default::default()
                },
                &principal,
            )
        };
        let version = saved.updated_at.to_rfc3339();
        let new_fields = HashMap::from([("password".into(), "new-password".into())]);
        let stale = (saved.updated_at - chrono::Duration::seconds(1)).to_rfc3339();
        assert_eq!(
            api.update_credential(replace(new_fields.clone(), stale))
                .await
                .unwrap_err()
                .code(),
            tonic::Code::FailedPrecondition
        );
        assert_eq!(
            api.update_credential(replace(HashMap::new(), version.clone()))
                .await
                .unwrap_err()
                .code(),
            tonic::Code::InvalidArgument
        );
        let updated = api
            .update_credential(replace(new_fields.clone(), version.clone()))
            .await
            .unwrap()
            .into_inner()
            .credential
            .unwrap();
        assert_eq!(updated.id, address.credential.to_string());
        assert_eq!(updated.name, saved.name);
        assert_eq!(updated.public_meta, HashMap::from_iter(public_meta));
        assert!(!updated.encryption_key_mismatch);
        assert_eq!(
            api.update_credential(replace(new_fields, version))
                .await
                .unwrap_err()
                .code(),
            tonic::Code::FailedPrecondition
        );

        api.update_credential(request(
            pb::UpdateCredentialRequest {
                id: updated.id,
                name: "Renamed".into(),
                fields: HashMap::from([("password".into(), String::new())]),
                ..Default::default()
            },
            &principal,
        ))
        .await
        .unwrap();
        let encrypted = credentials::sealed(&pool, address).await.unwrap().unwrap();
        assert_eq!(encrypted.metadata.key_id, key.public().id());
        assert_eq!(encrypted.sealed_fields.0.len(), 1);
        assert_eq!(
            key.open_fields(address, &encrypted.sealed_fields.0)
                .unwrap()
                .get("password"),
            Some("new-password")
        );

        let id = api
            .test_credential(test())
            .await
            .unwrap()
            .into_inner()
            .job_id;
        let job = credential_jobs::claim(&pool).await.unwrap().unwrap();
        assert_eq!(job.id.to_string(), id);
        assert_eq!(job.credential_id, address.credential);
    }
}
