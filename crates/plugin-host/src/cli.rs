//! Packaging and local runtime checks need no database or running server.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use clap::Subcommand;
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use wormation_credentials::NoCredentials;
use wormation_nodes::{NodeContext, NodeResult, PortItems, Registry, RunInfo};

use crate::{Limits, Runtime, read_component, tenant::Manifest};

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Bundle a manifest and a component into a .wormation-plugin file.
    Pack {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        component: PathBuf,
        #[arg(long)]
        output: PathBuf,
        /// File containing a hex Ed25519 seed.
        #[arg(long)]
        signing_key: Option<PathBuf>,
    },
    /// Run a .wasm component or .wormation-plugin bundle locally against a JSON item array.
    Test {
        file: PathBuf,
        #[arg(long)]
        items: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        kind: Option<String>,
    },
}

#[derive(Deserialize, Serialize)]
struct Bundle {
    manifest: Manifest,
    component: String,
}

pub async fn run(command: &Command) -> Result<()> {
    match command {
        Command::Pack {
            manifest,
            component,
            output,
            signing_key,
        } => pack(manifest, component, output, signing_key.as_deref()),
        Command::Test {
            file,
            items,
            config,
            kind,
        } => test(file, items, config.as_deref(), kind.as_deref()).await,
    }
}

fn pack(manifest: &Path, component: &Path, output: &Path, key: Option<&Path>) -> Result<()> {
    let text = std::fs::read_to_string(manifest)?;
    let mut manifest: Manifest = if manifest.extension().is_some_and(|ext| ext == "toml") {
        toml::from_str(&text).context("read manifest TOML")?
    } else {
        serde_json::from_str(&text).context("read manifest JSON")?
    };
    manifest.validate()?;
    let bytes = read_component(component)?;
    if let Some(key) = key {
        let seed: [u8; 32] = hex::decode(std::fs::read_to_string(key)?.trim())?
            .try_into()
            .map_err(|_| anyhow::anyhow!("expected a 32-byte Ed25519 seed"))?;
        manifest.signature = None;
        let signature = SigningKey::from_bytes(&seed)
            .sign(&manifest.signing_message(Sha256::digest(&bytes).into())?);
        manifest.signature = Some(hex::encode(signature.to_bytes()));
    }
    let output_bytes = serde_json::to_vec(&Bundle {
        manifest,
        component: STANDARD.encode(bytes),
    })?;
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)?;
    file.write_all(&output_bytes)?;
    println!("Wrote {}", output.display());
    Ok(())
}

async fn test(file: &Path, items: &Path, config: Option<&Path>, kind: Option<&str>) -> Result<()> {
    let bytes = match file.extension().and_then(|ext| ext.to_str()) {
        Some("wormation-plugin" | "rmplugin") => {
            let bundle: Bundle = serde_json::from_slice(&std::fs::read(file)?)?;
            STANDARD.decode(bundle.component)?
        }
        _ => read_component(file)?,
    };
    let runtime = Runtime::new(Limits::default(), Default::default(), None)?;
    let mut registry = Registry::default();
    runtime.register_component(&mut registry, &bytes, &BTreeMap::new())?;
    let descriptors = registry.descriptors();
    let kind = match (kind, descriptors.as_slice()) {
        (Some(kind), _) => kind,
        (None, [descriptor]) => descriptor.kind.as_ref(),
        _ => anyhow::bail!("specify --kind for a component that exports several nodes"),
    };
    let node = registry
        .get(kind)
        .with_context(|| format!("unknown kind `{kind}`"))?;
    let values: Vec<Value> = serde_json::from_slice(&std::fs::read(items)?)?;
    ensure!(
        values.iter().all(Value::is_object),
        "input items must be JSON objects"
    );
    let config = match config {
        Some(path) => serde_json::from_slice(&std::fs::read(path)?)?,
        None => json!({}),
    };
    let output = node
        .execute(NodeContext {
            node_id: "local",
            config: &config,
            inputs: PortItems::from([("main".into(), values)]),
            run: RunInfo {
                tenant_id: None,
                run_id: "local-test",
                manual: true,
                input: &Value::Null,
                variables: &Value::Null,
            },
            resumed: false,
            credentials: &NoCredentials,
            collect_item_errors: false,
            cancellation: CancellationToken::new(),
            node_outputs: None,
            lineage: None,
            ai: None,
        })
        .await?;
    match output {
        NodeResult::Output(ports) => println!("{}", serde_json::to_string_pretty(&ports)?),
        NodeResult::Suspend { until } => println!("{}", json!({"resumeAt": until})),
        _ => anyhow::bail!("unsupported plugin result"),
    }
    Ok(())
}
