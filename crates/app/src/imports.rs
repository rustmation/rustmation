use std::collections::BTreeMap;

use rustmation_db::{PgPool, Uuid, flows::FlowRow};
use rustmation_n8n_import::Imported;
use rustmation_nodes::{CredentialField, Registry};

use crate::{Error, Result, flows};

pub fn preview(
    registry: &Registry,
    workflow: &str,
    credentials: &BTreeMap<String, String>,
) -> Result<Imported> {
    let mut import = rustmation_n8n_import::convert(workflow)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    // Some nodes require a new credential even when the export did not include
    // a source reference (for example an AI Agent's model attachment).
    for node in &import.definition.nodes {
        if let Some(implementation) = registry.get(&node.kind) {
            for field in implementation.credential_fields(&node.config) {
                if field.required
                    && !import
                        .credentials
                        .iter()
                        .any(|entry| entry.node_id == node.id && entry.field == field.field)
                {
                    import.credentials.push(rustmation_n8n_import::Credential {
                        node_id: node.id.clone(),
                        field: field.field.into(),
                        source_type: node.kind.clone(),
                        name: format!("{} · {}", node.name, field.field),
                    });
                }
            }
        }
    }
    import.bind(credentials);
    Ok(import)
}

pub fn validation(registry: &Registry, import: &Imported) -> Result<()> {
    flows::validate(registry, &import.definition)?;
    registry
        .credential_references(&import.definition)
        .map_err(Error::Invalid)?;
    rustmation_triggers::registrations(&import.definition)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    Ok(())
}

pub fn credential_field(
    registry: &Registry,
    import: &Imported,
    placeholder: &rustmation_n8n_import::Credential,
) -> Option<CredentialField> {
    let node = import.definition.node(&placeholder.node_id)?;
    registry
        .get(&node.kind)?
        .credential_fields(&node.config)
        .iter()
        .find(|field| field.field == placeholder.field)
        .copied()
}

pub async fn save(
    pool: &PgPool,
    registry: &Registry,
    tenant: Uuid,
    import: &Imported,
    actor: Option<Uuid>,
) -> Result<FlowRow> {
    flows::save_version(
        pool,
        registry,
        tenant,
        flows::Save {
            id: None,
            name: &import.name,
            enabled: false,
            definition: &import.definition,
            settings: None,
            expected_updated_at: None,
        },
        rustmation_db::versions::Edit {
            actor,
            message: "Import n8n workflow",
            ..Default::default()
        },
    )
    .await
}
