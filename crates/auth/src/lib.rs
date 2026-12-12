//! Authentication for the Admin UI: local users with argon2id password
//! hashes and opaque bearer-token sessions stored in Postgres (only the
//! token's SHA-256 is persisted). OIDC will later be a second way to obtain a
//! [`Principal`].

pub mod api_tokens;
pub mod oidc;
mod rate_limit;
mod roles;

use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};
use chrono::Utc;
use sha2::{Digest, Sha256};
use wormation_db::{DbError, PgPool, Uuid, sessions, users};

pub use api_tokens::{ApiToken, Scope};
pub use rate_limit::RateLimiter;
pub use roles::Role;

pub fn publish_scope() -> Scope {
    if std::env::var("WORMATION_PUBLISH_ADMIN_ONLY").as_deref() == Ok("true") {
        Scope::Admin
    } else {
        Scope::FlowsWrite
    }
}
use subtle::ConstantTimeEq;

/// Sessions live this long after their last use.
pub const SESSION_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
pub const MIN_PASSWORD_LEN: usize = 8;

/// The authenticated caller.
#[derive(Debug, Clone, PartialEq)]
pub struct Principal {
    pub user_id: Option<Uuid>,
    pub tenant_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub api_token: Option<ApiToken>,
    pub role: Role,
    pub super_admin: bool,
}

impl Principal {
    pub fn internal_table_authority(&self) -> wormation_db::internal_tables::Authority {
        use wormation_db::internal_tables::{Access, Authority};
        let access = if !self.allows(Scope::TablesRead) {
            Access::None
        } else if self.allows(Scope::TablesWrite) {
            Access::Write
        } else {
            Access::Read
        };
        Authority {
            access,
            actor: self.user_id,
        }
    }

    pub fn allows(&self, scope: Scope) -> bool {
        self.role.allows(scope)
            && self
                .api_token
                .as_ref()
                .is_none_or(|token| token.scopes.contains(&scope))
    }

    pub fn session_user(&self) -> Option<Uuid> {
        self.user_id.filter(|_| self.api_token.is_none())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("password hashing failed: {0}")]
    Hash(String),
    #[error("password must be at least {MIN_PASSWORD_LEN} characters")]
    WeakPassword,
    #[error("a user with this email already exists")]
    DuplicateEmail,
    #[error("invalid email address")]
    InvalidEmail,
    #[error("unknown tenant `{0}`")]
    UnknownTenant(String),
    #[error("unknown API token scope `{0}`")]
    InvalidScope(String),
    #[error("provide a token name, at least one scope, and an expiry in the future if specified")]
    InvalidApiToken,
    #[error("a signed-in user with these permissions must issue the token")]
    TokenPermission,
}

pub type Result<T> = std::result::Result<T, AuthError>;

pub fn hash_password(password: &str) -> Result<String> {
    Ok(Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|e| AuthError::Hash(e.to_string()))?
        .to_string())
}

/// Constant-time check of a password against a PHC hash string.
pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub fn new_token() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}

fn session_expiry() -> chrono::DateTime<Utc> {
    Utc::now() + chrono::Duration::from_std(SESSION_TTL).expect("constant fits")
}

/// Hash compared against when the email is unknown, so a login takes the
/// same time whether or not the account exists.
fn dummy_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hash_password("wormation-timing-equalizer").expect("hashing works"))
}

/// Checks credentials and opens a session. Returns the bearer token, or
/// `None` for a wrong email or password (deliberately indistinguishable).
pub async fn login(
    pool: &PgPool,
    email: &str,
    password: &str,
) -> Result<Option<(String, Principal)>> {
    Ok(local_login(pool, email, password, false)
        .await?
        .map(|session| (session.token, session.principal)))
}

pub struct LoginSession {
    pub token: String,
    pub csrf: Option<String>,
    pub principal: Principal,
}

pub async fn local_login(
    pool: &PgPool,
    email: &str,
    password: &str,
    browser: bool,
) -> Result<Option<LoginSession>> {
    let user = users::find_by_email(pool, email.trim()).await?;
    let hash = user
        .as_ref()
        .filter(|user| !user.password_hash.is_empty())
        .map_or_else(|| dummy_hash().to_owned(), |u| u.password_hash.clone());
    let password = password.to_owned();
    // Argon2 is deliberately slow; keep it off the async executor threads.
    let valid = tokio::task::spawn_blocking(move || verify_password(&hash, &password))
        .await
        .map_err(|e| AuthError::Hash(e.to_string()))?;
    let Some(user) = user.filter(|user| valid && !user.password_hash.is_empty()) else {
        return Ok(None);
    };
    let memberships = wormation_db::team::memberships(pool, user.id).await?;
    let Some(tenant) = memberships
        .iter()
        .filter(|membership| membership.local_login)
        .find(|membership| membership.id == user.tenant_id)
        .or_else(|| memberships.iter().find(|membership| membership.local_login))
    else {
        return Ok(None);
    };
    let session = open_session(pool, user.id, tenant.id, browser, true).await?;
    if session.is_some() {
        wormation_db::team::audit(
            pool,
            tenant.id,
            Some(user.id),
            "auth.password_login",
            Some(user.id),
            &serde_json::Value::Null,
        )
        .await?;
    }
    Ok(session)
}

pub async fn open_session(
    pool: &PgPool,
    user: Uuid,
    tenant: Uuid,
    browser: bool,
    password_login: bool,
) -> Result<Option<LoginSession>> {
    let token = new_token();
    let csrf = browser.then(new_token);
    let csrf_hash = csrf.as_deref().map(token_hash);
    let hash = token_hash(&token);
    sessions::create(
        pool,
        &hash,
        user,
        tenant,
        csrf_hash.as_deref(),
        password_login,
        session_expiry(),
    )
    .await?;
    Ok(sessions::touch(pool, &hash, session_expiry())
        .await?
        .map(|session| LoginSession {
            token,
            csrf,
            principal: principal(session),
        }))
}

fn principal(user: sessions::SessionUser) -> Principal {
    Principal {
        user_id: Some(user.user_id),
        tenant_id: user.tenant_id,
        email: user.email,
        display_name: user.display_name,
        api_token: None,
        role: user.role.parse().unwrap_or(Role::Viewer),
        super_admin: user.super_admin,
    }
}

pub async fn authenticate_cookie(
    pool: &PgPool,
    token: &str,
    csrf: &str,
) -> Result<Option<Principal>> {
    if token.len() != 64 || csrf.len() != 64 {
        return Ok(None);
    }
    let session = sessions::touch(pool, &token_hash(token), session_expiry()).await?;
    Ok(session
        .filter(|session| {
            session
                .csrf_hash
                .as_deref()
                .is_some_and(|expected| bool::from(expected.ct_eq(&token_hash(csrf))))
        })
        .map(principal))
}

/// Resolves a bearer token to its user and extends the session.
pub async fn authenticate(pool: &PgPool, token: &str) -> Result<Option<Principal>> {
    if token.starts_with(api_tokens::PREFIX) {
        return api_tokens::authenticate(pool, token).await;
    }
    if token.len() != 64 {
        return Ok(None);
    }
    Ok(sessions::touch(pool, &token_hash(token), session_expiry())
        .await?
        .filter(|s| s.csrf_hash.is_none())
        .map(principal))
}

pub async fn logout(pool: &PgPool, token: &str) -> Result<()> {
    sessions::delete(pool, &token_hash(token)).await?;
    Ok(())
}

/// Creates a local user in the tenant with the given slug.
pub async fn create_user(
    pool: &PgPool,
    tenant_slug: &str,
    email: &str,
    display_name: &str,
    password: &str,
) -> Result<users::UserRow> {
    let email = validate_local_user(email, password)?;
    let tenant = users::tenant_by_slug(pool, tenant_slug)
        .await?
        .ok_or_else(|| AuthError::UnknownTenant(tenant_slug.into()))?;
    let hash = hash_password(password)?;
    users::create(pool, tenant, email, display_name.trim(), &hash)
        .await
        .map_err(|e| {
            if e.is_unique_violation() {
                AuthError::DuplicateEmail
            } else {
                e.into()
            }
        })
}

fn validate_local_user<'a>(email: &'a str, password: &str) -> Result<&'a str> {
    let email = email.trim();
    if !email.contains('@') || email.len() < 3 {
        return Err(AuthError::InvalidEmail);
    }
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(AuthError::WeakPassword);
    }
    Ok(email)
}

/// Creates the first user in the default tenant if there are no users yet.
/// Returns whether a user was created.
pub async fn bootstrap_admin(pool: &PgPool, email: &str, password: &str) -> Result<bool> {
    if users::count(pool).await? > 0 {
        return Ok(false);
    }
    let email = validate_local_user(email, password)?;
    let tenant = users::tenant_by_slug(pool, "default")
        .await?
        .ok_or_else(|| AuthError::UnknownTenant("default".into()))?;
    Ok(users::create_first(pool, tenant, email, &hash_password(password)?).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies() {
        let hash = hash_password("correct horse").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password(&hash, "correct horse"));
        assert!(!verify_password(&hash, "wrong"));
        assert!(!verify_password("not a hash", "x"));
    }

    #[test]
    fn tokens_are_random_and_hashed() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert_eq!(token_hash(&a).len(), 32);
    }

    /// Needs Postgres: `just test-db`.
    #[sqlx::test(migrator = "wormation_db::MIGRATOR")]
    #[ignore = "needs Postgres (just test-db)"]
    async fn concurrent_bootstrap_creates_one_user(pool: PgPool) {
        let (first, second) = tokio::join!(
            bootstrap_admin(&pool, "first@example.com", "s3cret-pass"),
            bootstrap_admin(&pool, "other@example.com", "s3cret-pass"),
        );
        assert_ne!(first.unwrap(), second.unwrap());
        assert_eq!(users::count(&pool).await.unwrap(), 1);
    }

    #[sqlx::test(migrator = "wormation_db::MIGRATOR")]
    #[ignore = "needs Postgres (just test-db)"]
    async fn login_session_lifecycle(pool: PgPool) {
        assert!(
            bootstrap_admin(&pool, "admin@example.com", "s3cret-pass")
                .await
                .unwrap()
        );
        assert!(
            !bootstrap_admin(&pool, "other@example.com", "s3cret-pass")
                .await
                .unwrap()
        );
        assert!(matches!(
            create_user(&pool, "default", "ADMIN@example.com", "", "s3cret-pass").await,
            Err(AuthError::DuplicateEmail)
        ));

        assert!(
            login(&pool, "admin@example.com", "nope")
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            login(&pool, "ghost@example.com", "s3cret-pass")
                .await
                .unwrap()
                .is_none()
        );
        let (token, principal) = login(&pool, "Admin@Example.com", "s3cret-pass")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(principal.tenant_id, wormation_db::DEFAULT_TENANT_ID);

        assert_eq!(authenticate(&pool, &token).await.unwrap(), Some(principal));
        logout(&pool, &token).await.unwrap();
        assert_eq!(authenticate(&pool, &token).await.unwrap(), None);
    }
}
