pub mod bundles;
pub mod environments;
pub mod events;
pub mod flows;
pub mod git;
pub mod imports;
pub mod runs;
pub mod version_diff;

use rustmation_db::DbError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("{0}")]
    Conflict(&'static str),
    #[error("{0}")]
    AlreadyExists(&'static str),
    #[error(transparent)]
    Database(DbError),
}

impl From<DbError> for Error {
    fn from(error: DbError) -> Self {
        match error {
            DbError::InvalidCredentialReference
            | DbError::InvalidErrorFlow
            | DbError::Trigger(_) => Self::Invalid(error.to_string()),
            DbError::WebhookPathTaken => {
                Self::AlreadyExists("webhook path is already registered for this tenant")
            }
            other => Self::Database(other),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
