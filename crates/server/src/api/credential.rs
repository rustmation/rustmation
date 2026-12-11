use std::{collections::BTreeMap, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rustmation_credentials::{Address, Error, SealKey, SecretFields, descriptor, oauth};
use rustmation_db::{Uuid, credential_jobs, credentials};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use super::{
    db_err, parse_id,
    pb::{self, credential_service_server::CredentialService},
};
use crate::{AppState, auth};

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
        let tenant = auth::tenant(&req)?;
        let rows = credentials::list(&self.state.pool, tenant)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::ListCredentialsResponse {
            credentials: rows.into_iter().map(to_pb).collect(),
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
        let (public_meta, secrets) = kind
            .split(req.fields.into_iter().collect(), true)
            .map_err(invalid_field)?;
        let verifier = inbound_verifier(kind, &secrets, &public_meta).await?;
        let sealed_fields = key
            .seal_fields(address, &secrets)
            .map_err(|_| Status::internal("credential encryption failed"))?;
        let credential = credentials::create(
            &self.state.pool,
            credentials::Create {
                address,
                owner,
                name,
                kind: kind.id,
                key_id: &key.id(),
                sealed_fields: &sealed_fields,
                public_meta: &public_meta,
                inbound_verifier: verifier.as_deref(),
            },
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
            credential: Some(to_pb(credential)),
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
        let (mut public_meta, secrets) = kind
            .split(req.fields.into_iter().collect(), false)
            .map_err(invalid_field)?;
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
        let updated = credentials::update(
            pool,
            address,
            name,
            &key.id(),
            &sealed_fields,
            &public_meta,
            verifier.as_deref(),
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
            credential: Some(to_pb(updated)),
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
        let current = credentials::get(pool, address)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("credential not found"))?;
        if !descriptor::by_id(&current.kind).is_some_and(|kind| kind.testable()) {
            return Err(Status::failed_precondition(
                "this credential type has no connection test",
            ));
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
        let redirect = self.state.oauth_redirect.as_ref().ok_or_else(|| {
            Status::failed_precondition("RUSTMATION_PUBLIC_BASE_URL is not configured")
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

    async fn begin_model_list(
        &self,
        req: Request<pb::BeginModelListRequest>,
    ) -> Result<Response<pb::BeginModelListResponse>, Status> {
        let purpose = match pb::ModelListPurpose::try_from(req.get_ref().purpose) {
            Ok(pb::ModelListPurpose::Unspecified) => None,
            Ok(pb::ModelListPurpose::Chat) => Some(rustmation_ai::ModelPurpose::Chat),
            Ok(pb::ModelListPurpose::Embedding) => Some(rustmation_ai::ModelPurpose::Embedding),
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
        let (allowed, message) = if purpose == Some(rustmation_ai::ModelPurpose::Embedding) {
            (
                rustmation_ai::EMBEDDING_CREDENTIALS,
                "select a credential that supports embeddings",
            )
        } else {
            (
                rustmation_ai::CHAT_CREDENTIALS,
                "select an AI provider credential",
            )
        };
        if !allowed.contains(&current.kind.as_str()) {
            return Err(Status::invalid_argument(message));
        }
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
    let hash = tokio::task::spawn_blocking(move || rustmation_auth::hash_password(&value))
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

fn to_pb(row: credentials::Metadata) -> pb::Credential {
    pb::Credential {
        id: row.id.to_string(),
        name: row.name,
        r#type: row.kind,
        public_meta: row.public_meta.0.into_iter().collect(),
        created_at: row.created_at.to_rfc3339(),
        updated_at: row.updated_at.to_rfc3339(),
    }
}
