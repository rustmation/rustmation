use std::{fs::OpenOptions, io::Write as _, path::Path};

use anyhow::{Context, Result, bail};
use rustmation_credentials::OpenKey;
use zeroize::Zeroizing;

use crate::Config;

pub fn generate(path: &Path) -> Result<()> {
    let key = OpenKey::generate();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    writeln!(file, "{}", key.export_hex().as_str())
        .with_context(|| format!("writing {}", path.display()))?;
    file.sync_all()?;
    println!("{}", key.public().to_hex());
    Ok(())
}

fn read(path: &Path) -> Result<OpenKey> {
    let encoded = Zeroizing::new(
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?,
    );
    Ok(OpenKey::from_hex(&encoded)?)
}

pub fn configured(config: &Config) -> Result<Option<OpenKey>> {
    match (
        config
            .credentials_private_key
            .as_deref()
            .filter(|value| !value.trim().is_empty()),
        config
            .credentials_private_key_file
            .as_deref()
            .filter(|path| !path.as_os_str().is_empty()),
    ) {
        (Some(_), Some(_)) => bail!("configure only one source for the worker private key"),
        (Some(value), None) => Ok(Some(OpenKey::from_hex(value)?)),
        (None, Some(path)) => Ok(Some(read(path)?)),
        (None, None) => Ok(None),
    }
}

pub async fn rotate(config: &Config, new_path: &Path) -> Result<()> {
    let old = configured(config)?.context("the old worker private key is not configured")?;
    let new = read(new_path)?;
    let database = config
        .database_url
        .as_deref()
        .context("DATABASE_URL (or --database-url) is required")?;
    let pool = rustmation_db::connect(database, 1).await?;
    let changed = rustmation_db::credentials::rotate(&pool, &old, &new).await?;
    println!(
        "Rotated {changed} credentials; new key ID: {}",
        new.public().id()
    );
    Ok(())
}
