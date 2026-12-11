use crate::{PgPool, Result};

/// Installation-wide settings, shared by every tenant and server replica.
pub async fn defaults(pool: &PgPool) -> Result<Option<(i32, i32)>> {
    Ok(
        sqlx::query_as("SELECT light_scheme, dark_scheme FROM appearance_defaults WHERE singleton")
            .fetch_optional(pool)
            .await?,
    )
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
