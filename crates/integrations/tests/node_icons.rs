//! Keeps `admin-ui/src/lib/node-icons.json` in step with the node descriptors.
//!
//! The Admin UI test `src/lib/icons.test.ts` checks that every icon listed there
//! resolves to a registered glyph. Refresh the file with `just icons`.

use std::path::PathBuf;

use rustmation_nodes::{BuiltinOptions, Registry};
use serde_json::{Value, json};

const UPDATE_ENV: &str = "RUSTMATION_UPDATE_ICON_MANIFEST";

fn manifest_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../admin-ui/src/lib/node-icons.json")
}

#[tokio::test]
async fn icon_manifest_is_current() {
    let mut registry = Registry::with_builtins(&BuiltinOptions {
        enable_shell: true,
        enable_vector_store: true,
        ..Default::default()
    });
    // S3 and SFTP keep the pool for staged files; it never connects here.
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://localhost/unused")
        .expect("lazy pool");
    rustmation_integrations::register(&mut registry, pool);

    let mut nodes: Vec<Value> = registry
        .descriptors()
        .into_iter()
        .map(|d| json!({"kind": d.kind, "category": d.category, "icon": d.icon}))
        .collect();
    nodes.sort_by(|a, b| a["kind"].as_str().cmp(&b["kind"].as_str()));
    let expected = serde_json::to_string_pretty(&nodes).unwrap() + "\n";

    let path = manifest_path();
    if std::env::var_os(UPDATE_ENV).is_some() {
        std::fs::write(&path, &expected).expect("write manifest");
        return;
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        actual == expected,
        "{} is out of date; run `just icons`",
        path.display()
    );
}
