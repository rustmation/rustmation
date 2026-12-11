use chrono::Duration;
use rustmation_credentials::{
    Address, CredentialResolver, OpenKey, ResolveError, Resolved, SecretFields, oauth,
};
use rustmation_db::{PgPool, Uuid, credentials};
use rustmation_nodes::HttpOptions;

pub struct OAuth {
    client: reqwest::Client,
    options: HttpOptions,
}

impl OAuth {
    pub fn new(options: HttpOptions) -> Self {
        Self {
            client: options.authenticated_client(),
            options,
        }
    }

    pub async fn exchange(
        &self,
        credential: &Resolved,
        grant: oauth::Grant<'_>,
    ) -> Result<SecretFields, oauth::Error> {
        let url = credential
            .public
            .get("tokenUrl")
            .and_then(|url| reqwest::Url::parse(url).ok())
            .ok_or(oauth::Error::Incomplete)?;
        if !self.options.allows(&url) {
            return Err(oauth::Error::NetworkPolicy);
        }
        oauth::exchange(&self.client, credential, grant).await
    }
}

pub struct Resolver<'a> {
    pub pool: &'a PgPool,
    pub tenant: Uuid,
    pub key: Option<&'a OpenKey>,
    pub oauth: &'a OAuth,
}

#[async_trait::async_trait]
impl CredentialResolver for Resolver<'_> {
    async fn resolve(&self, id: Uuid) -> Result<Resolved, ResolveError> {
        let key = self.key.ok_or(ResolveError::Unavailable)?;
        let address = Address {
            tenant: self.tenant,
            credential: id,
        };
        let (version, mut credential) = self.load(key, address).await?;
        if oauth::token_is_valid_for(&credential.secrets, Duration::seconds(30)) {
            return Ok(credential);
        }
        let grant = match credential.kind.as_str() {
            oauth::CLIENT_CREDENTIALS => oauth::Grant::ClientCredentials,
            oauth::AUTHORIZATION_CODE => match credential.secrets.get("refreshToken") {
                Some(refresh) => oauth::Grant::Refresh(refresh),
                None if oauth::token_is_valid_for(&credential.secrets, Duration::zero()) => {
                    return Ok(credential);
                }
                None => return Err(oauth::Error::NotAuthorized.into()),
            },
            _ => return Ok(credential),
        };
        let tokens = match self.oauth.exchange(&credential, grant).await {
            Ok(tokens) => tokens,
            Err(error) => {
                let (_, reread) = self.load(key, address).await?;
                return if oauth::token_is_valid_for(&reread.secrets, Duration::zero()) {
                    Ok(reread)
                } else {
                    Err(error.into())
                };
            }
        };
        if self.persist(key, address, version, &tokens).await? {
            credential.secrets.extend(tokens);
            return Ok(credential);
        }
        let (_, updated) = self.load(key, address).await?;
        if oauth::token_is_valid_for(&updated.secrets, Duration::zero()) {
            Ok(updated)
        } else {
            Err(ResolveError::Changed)
        }
    }
}

impl Resolver<'_> {
    pub async fn load(
        &self,
        key: &OpenKey,
        address: Address,
    ) -> Result<(chrono::DateTime<chrono::Utc>, Resolved), ResolveError> {
        let encrypted = credentials::sealed(self.pool, address)
            .await
            .map_err(|_| ResolveError::Load)?
            .ok_or(ResolveError::NotFound)?;
        if encrypted.key_id != key.public().id() {
            return Err(ResolveError::Invalid);
        }
        let secrets = key
            .open_fields(address, &encrypted.sealed_fields.0)
            .map_err(|_| ResolveError::Invalid)?;
        Ok((
            encrypted.metadata.updated_at,
            Resolved {
                kind: encrypted.metadata.kind,
                public: encrypted.metadata.public_meta.0,
                secrets,
            },
        ))
    }

    pub async fn persist(
        &self,
        key: &OpenKey,
        address: Address,
        version: chrono::DateTime<chrono::Utc>,
        tokens: &SecretFields,
    ) -> Result<bool, ResolveError> {
        let public = key.public();
        let sealed = public
            .seal_fields(address, tokens)
            .map_err(|_| ResolveError::Invalid)?;
        credentials::store_tokens(self.pool, address, version, &public.id(), &sealed)
            .await
            .map_err(|_| ResolveError::Load)
    }
}
