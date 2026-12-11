use crate::{PgPool, Result};

pub struct Logo {
    pub mime_type: String,
    pub data: Vec<u8>,
}

/// Installation-wide settings, shared by every tenant and server replica.
#[derive(Default, sqlx::FromRow)]
pub struct Defaults {
    pub light_scheme: i32,
    pub dark_scheme: i32,
    logo_mime_type: Option<String>,
    logo_data: Option<Vec<u8>>,
}

impl Defaults {
    pub fn into_logo(self) -> Option<Logo> {
        self.logo_mime_type
            .zip(self.logo_data)
            .map(|(mime_type, data)| Logo { mime_type, data })
    }
}

pub async fn defaults(pool: &PgPool) -> Result<Defaults> {
    Ok(sqlx::query_as(
        "SELECT light_scheme, dark_scheme, logo_mime_type, logo_data
         FROM appearance_defaults WHERE singleton",
    )
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

pub async fn set_defaults(pool: &PgPool, light: i32, dark: i32) -> Result<()> {
    sqlx::query(
        "INSERT INTO appearance_defaults (singleton, light_scheme, dark_scheme)
         VALUES (TRUE, $1, $2)
         ON CONFLICT (singleton) DO UPDATE
         SET light_scheme = EXCLUDED.light_scheme, dark_scheme = EXCLUDED.dark_scheme",
    )
    .bind(light)
    .bind(dark)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_logo(pool: &PgPool, logo: Option<&Logo>) -> Result<()> {
    sqlx::query(
        "INSERT INTO appearance_defaults (singleton, logo_mime_type, logo_data)
         VALUES (TRUE, $1, $2)
         ON CONFLICT (singleton) DO UPDATE
         SET logo_mime_type = EXCLUDED.logo_mime_type, logo_data = EXCLUDED.logo_data",
    )
    .bind(logo.map(|logo| logo.mime_type.as_str()))
    .bind(logo.map(|logo| logo.data.as_slice()))
    .execute(pool)
    .await?;
    Ok(())
}
