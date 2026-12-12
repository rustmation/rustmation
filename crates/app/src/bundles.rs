use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Postgres, Transaction, types::Json};
use wormation_db::{
    PgPool, Uuid, credentials, environments as store_env, flows as store, retention::FlowSettings,
    versions,
};
use wormation_engine::FlowDefinition;
use wormation_nodes::Registry;

use crate::{Error, Result, environments, flows};

pub const MAX_FLOWS: usize = 50;
pub const MAX_FLEET_FLOWS: usize = 200;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const FORMAT: u32 = 1;
const FLEET_FORMAT: u32 = 2;
pub(crate) const PLACEHOLDER: &str = "rustmation:credential:";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Credential {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Workflow {
    pub key: Uuid,
    pub name: String,
    pub definition: FlowDefinition,
    pub settings: FlowSettings,
    pub credentials: Vec<Credential>,
}

#[derive(Serialize, Deserialize)]
pub struct Bundle {
    pub format: u32,
    pub variables: BTreeMap<String, Value>,
    pub flows: Vec<Workflow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FleetBundle {
    format: u32,
    batches: Vec<Vec<Workflow>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BundleFile {
    Fleet(FleetBundle),
    Single(Bundle),
}

pub fn bundle(flows: Vec<Workflow>, variables: BTreeMap<String, Value>) -> Bundle {
    Bundle {
        format: FORMAT,
        variables,
        flows,
    }
}

pub fn canonical_json(input: &impl Serialize) -> serde_json::Result<String> {
    let mut value = serde_json::to_value(input)?;
    value.sort_all_objects();
    serde_json::to_string_pretty(&value)
}

pub fn decode(text: &str) -> Result<Bundle> {
    if text.len() > MAX_BYTES {
        return Err(Error::Invalid("bundle exceeds 2 MiB".into()));
    }
    let file: BundleFile = serde_json::from_str(text)
        .map_err(|error| Error::Invalid(format!("invalid bundle JSON: {error}")))?;
    match file {
        BundleFile::Single(bundle)
            if bundle.format == FORMAT
                && bundle.flows.len() <= MAX_FLOWS
                && bundle.variables.len() <= 128 =>
        {
            Ok(bundle)
        }
        BundleFile::Fleet(bundle)
            if bundle.format == FLEET_FORMAT
                && bundle
                    .batches
                    .iter()
                    .all(|batch| !batch.is_empty() && batch.len() <= MAX_FLOWS)
                && bundle.batches.iter().map(Vec::len).sum::<usize>() <= MAX_FLEET_FLOWS =>
        {
            Ok(Bundle {
                format: FLEET_FORMAT,
                variables: BTreeMap::new(),
                flows: bundle.batches.into_iter().flatten().collect(),
            })
        }
        _ => Err(Error::Invalid(
            "unsupported bundle format or too many flows or variables".into(),
        )),
    }
}

fn walk_strings(
    value: &mut Value,
    replace: &mut impl FnMut(&mut String) -> Result<()>,
) -> Result<()> {
    match value {
        Value::Array(values) => values
            .iter_mut()
            .try_for_each(|value| walk_strings(value, replace)),
        Value::Object(object) => object
            .values_mut()
            .try_for_each(|value| walk_strings(value, replace)),
        Value::String(value) => replace(value),
        _ => Ok(()),
    }
}

fn linked_flow(raw: &mut Value, map: &BTreeMap<Uuid, Uuid>) -> Result<()> {
    let target: Uuid = raw
        .as_str()
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| Error::Invalid("a bundled flow reference must be a saved flow ID".into()))?;
    let id = map
        .get(&target)
        .ok_or_else(|| Error::Invalid(format!("include referenced flow {target} in the bundle")))?;
    *raw = Value::String(id.to_string());
    Ok(())
}

pub(crate) fn credential_ids(
    registry: &Registry,
    definition: &FlowDefinition,
) -> Result<BTreeSet<Uuid>> {
    let mut ids = registry
        .credential_references(definition)
        .map_err(Error::Invalid)?
        .into_iter()
        .map(|reference| reference.id)
        .collect::<BTreeSet<_>>();
    // A credential can still be selected in a saved node whose authentication
    // mode is currently disabled. Make those fields portable too.
    for node in &definition.nodes {
        let Some(implementation) = registry.get(&node.kind) else {
            continue;
        };
        for field in implementation.descriptor().credentials {
            if let Some(value) = node
                .config
                .get(field.field)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                ids.insert(value.parse().map_err(|_| {
                    Error::Invalid(format!("invalid credential reference in node {}", node.id))
                })?);
            }
        }
    }
    Ok(ids)
}

fn rewrite_graph(
    definition: &mut FlowDefinition,
    settings: &mut FlowSettings,
    flow_ids: &BTreeMap<Uuid, Uuid>,
    mut credential: impl FnMut(&mut String) -> Result<()>,
) -> Result<()> {
    if let Some(target) = settings.error_flow_id {
        settings.error_flow_id =
            Some(*flow_ids.get(&target).ok_or_else(|| {
                Error::Invalid(format!("include error flow {target} in the bundle"))
            })?);
    }
    for node in &mut definition.nodes {
        node.pin_data.clear();
        if let Some(position) = &mut node.position {
            position.x = (position.x * 100.0).round() / 100.0;
            position.y = (position.y * 100.0).round() / 100.0;
        }
        if node.kind == wormation_triggers::subflow::EXECUTE_KIND {
            let target = node
                .config
                .get_mut("flowId")
                .ok_or_else(|| Error::Invalid("bundled Execute Flow node needs a target".into()))?;
            linked_flow(target, flow_ids)?;
        }
        if node.kind == "ai.agent" {
            // Agent tools accept either JSON text or a native array.
            if let Some(text) = node.config["tools"]
                .as_str()
                .filter(|text| !text.trim().is_empty())
            {
                node.config["tools"] = serde_json::from_str(text)
                    .map_err(|_| Error::Invalid("invalid agent tools JSON".into()))?;
            }
            if let Some(tools) = node.config.get_mut("tools").and_then(Value::as_array_mut) {
                for tool in tools {
                    if tool["kind"] == "flow" {
                        let target = tool.get_mut("flowId").ok_or_else(|| {
                            Error::Invalid("bundled flow tool needs a target".into())
                        })?;
                        linked_flow(target, flow_ids)?;
                    }
                }
            }
        }
        walk_strings(&mut node.config, &mut credential)?;
    }
    Ok(())
}

pub fn export_workflows(
    rows: Vec<versions::Portable>,
    credentials: &[credentials::Metadata],
    registry: &Registry,
) -> Result<Vec<Workflow>> {
    if rows.len() > MAX_FLOWS {
        return Err(Error::Invalid("select at most 50 flows".into()));
    }
    export(rows, credentials, registry)
}

pub fn export_fleet(
    mut rows: Vec<versions::Portable>,
    credentials: &[credentials::Metadata],
    registry: &Registry,
) -> Result<String> {
    if rows.len() > MAX_FLEET_FLOWS {
        return Err(Error::Invalid(
            "a fleet bundle can contain at most 200 published workflows".into(),
        ));
    }
    rows.sort_unstable_by_key(|row| row.portable_id);
    let workflows = export(rows, credentials, registry)?;
    canonical_json(&serde_json::json!({
        "format": FLEET_FORMAT,
        "batches": workflows.chunks(MAX_FLOWS).collect::<Vec<_>>(),
    }))
    .map_err(|_| Error::Invalid("fleet bundle could not be serialized".into()))
}

fn export(
    rows: Vec<versions::Portable>,
    credentials: &[credentials::Metadata],
    registry: &Registry,
) -> Result<Vec<Workflow>> {
    let ids = rows
        .iter()
        .map(|flow| (flow.id, flow.portable_id))
        .collect();
    let metadata: BTreeMap<_, _> = credentials
        .iter()
        .map(|credential| (credential.id, credential))
        .collect();
    rows.into_iter()
        .map(|row| {
            let references = credential_ids(registry, &row.definition.0)?;
            let mut descriptors = BTreeMap::new();
            for id in references {
                let metadata = metadata
                    .get(&id)
                    .ok_or(Error::NotFound("referenced credential"))?;
                descriptors.insert(
                    id.to_string(),
                    Credential {
                        name: metadata.name.clone(),
                        kind: metadata.kind.clone(),
                    },
                );
            }
            let required = descriptors
                .values()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            let mut definition = row.definition.0;
            let mut settings = row.settings.0;
            // Environment assignment is supplied by the deployment importing this bundle.
            settings.environment = None;
            settings.folder.clear();
            rewrite_graph(&mut definition, &mut settings, &ids, |value| {
                if let Some(descriptor) = descriptors.get(value) {
                    let index = required
                        .binary_search(descriptor)
                        .expect("descriptor collected above");
                    *value = format!("{PLACEHOLDER}{index}");
                }
                Ok(())
            })?;
            Ok(Workflow {
                key: row.portable_id,
                name: row.name,
                definition,
                settings,
                credentials: required,
            })
        })
        .collect()
}

pub struct Import {
    workflow: Workflow,
    local_id: Uuid,
    expected_version: Option<i64>,
    prepared: flows::Prepared,
}

pub type LocalFlows = BTreeMap<Uuid, (Uuid, i64)>;

pub async fn existing(pool: &PgPool, tenant: Uuid, keys: &[Uuid]) -> Result<LocalFlows> {
    Ok(versions::portable_ids(pool, tenant, keys)
        .await?
        .into_iter()
        .map(|(key, id, version)| (key, (id, version)))
        .collect())
}

pub fn prepare_import(
    input: Vec<Workflow>,
    environment: Option<&str>,
    local: &LocalFlows,
    credentials: &[credentials::Metadata],
    registry: &Registry,
) -> Result<Vec<Import>> {
    prepare_import_with(input, environment, local, registry, |required| {
        let mut matching = credentials.iter().filter(|credential| {
            credential.name == required.name && credential.kind == required.kind
        });
        match (matching.next(), matching.next()) {
            (Some(credential), None) => Ok(credential.id),
            _ => Err(Error::Invalid(format!(
                "configure exactly one {:?} credential named {:?}",
                required.kind, required.name
            ))),
        }
    })
}

pub(crate) fn prepare_import_with(
    input: Vec<Workflow>,
    environment: Option<&str>,
    local: &LocalFlows,
    registry: &Registry,
    credential: impl Fn(&Credential) -> Result<Uuid>,
) -> Result<Vec<Import>> {
    if let Some(environment) = environment {
        environments::validate_name(environment)?;
    }
    let mut ids: BTreeMap<_, _> = local.iter().map(|(key, (id, _))| (*key, *id)).collect();
    let mut keys = BTreeSet::new();
    for workflow in &input {
        if !keys.insert(workflow.key) {
            return Err(Error::Invalid("duplicate bundle flow key".into()));
        }
        ids.entry(workflow.key).or_insert_with(Uuid::new_v4);
    }
    input
        .into_iter()
        .map(|mut workflow| {
            let choices: Vec<Uuid> = workflow
                .credentials
                .iter()
                .map(&credential)
                .collect::<Result<_>>()?;
            rewrite_graph(
                &mut workflow.definition,
                &mut workflow.settings,
                &ids,
                |value| {
                    if let Some(index) = value.strip_prefix(PLACEHOLDER) {
                        let choice = index
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| choices.get(index))
                            .ok_or_else(|| {
                                Error::Invalid("invalid credential placeholder".into())
                            })?;
                        *value = choice.to_string();
                    }
                    Ok(())
                },
            )?;
            workflow.settings.environment = environment
                .filter(|environment| *environment != environments::DEFAULT)
                .map(str::to_owned);
            let prepared = flows::prepare(
                registry,
                &workflow.name,
                &workflow.definition,
                Some(&workflow.settings),
            )?;
            if credential_ids(registry, &workflow.definition)?
                .iter()
                .any(|id| !choices.contains(id))
            {
                return Err(Error::Invalid(
                    "bundle credential references must use placeholders".into(),
                ));
            }
            Ok(Import {
                local_id: ids[&workflow.key],
                expected_version: local.get(&workflow.key).map(|(_, version)| *version),
                workflow,
                prepared,
            })
        })
        .collect()
}

pub async fn write(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    imports: &[Import],
    actor: Option<Uuid>,
    message: &str,
) -> Result<Vec<(Uuid, Uuid, i64)>> {
    write_authorized(
        tx,
        tenant,
        imports,
        wormation_db::internal_tables::Authority {
            actor,
            ..Default::default()
        },
        message,
    )
    .await
}

pub async fn write_authorized(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    imports: &[Import],
    authority: wormation_db::internal_tables::Authority,
    message: &str,
) -> Result<Vec<(Uuid, Uuid, i64)>> {
    write_scoped(tx, tenant, imports, authority, message, None).await
}

pub(crate) async fn write_scoped(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    imports: &[Import],
    authority: wormation_db::internal_tables::Authority,
    message: &str,
    package_scope: Option<(&str, Option<Uuid>)>,
) -> Result<Vec<(Uuid, Uuid, i64)>> {
    let mut result = Vec::with_capacity(imports.len());
    for import in imports {
        crate::packages::check_references(tx, tenant, &import.workflow.definition).await?;
    }
    for import in imports {
        let flow = &import.workflow;
        let access = crate::internal_tables::require_author(&flow.definition, authority.access)?;
        let published = package_scope.is_some_and(|(_, release)| release.is_some());
        if published
            && let Some(problem) =
                crate::internal_tables::diagnostics_in(tx, tenant, &flow.definition)
                    .await?
                    .into_iter()
                    .next()
        {
            return Err(Error::Invalid(problem));
        }
        let edit = versions::Edit {
            actor: authority.actor,
            table_authority: if published {
                wormation_db::internal_tables::Authority {
                    access,
                    ..authority
                }
            } else {
                Default::default()
            },
            message,
            expected_version: import.expected_version,
            ..Default::default()
        };
        let row = store::save_in(
            tx,
            tenant,
            store::Save {
                id: import.expected_version.map(|_| import.local_id),
                name: flow.name.trim(),
                definition: &flow.definition,
                enabled: false,
                settings: Some(&flow.settings),
                credentials: &import.prepared.credentials,
                registrations: &import.prepared.registrations,
            },
            &edit,
            Some((
                import.local_id,
                if package_scope.is_some() {
                    Uuid::new_v4()
                } else {
                    flow.key
                },
            )),
        )
        .await?
        .ok_or(Error::Conflict("a flow changed while importing"))?;
        if let Some((package, release)) = package_scope {
            wormation_db::packages::own(tx, tenant, row.id, package, release, flow.key).await?;
        }
        result.push((flow.key, row.id, row.draft_version));
    }
    for import in imports {
        store::validate_error_flow(
            &mut **tx,
            tenant,
            Some(import.local_id),
            Some(&import.workflow.settings),
        )
        .await?;
    }
    Ok(result)
}

pub async fn write_variables(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    environment: &str,
    values: BTreeMap<String, Value>,
) -> Result<()> {
    store_env::lock(tx, tenant).await?;
    for (name, value) in values {
        let variable = store_env::Variable {
            environment: environment.into(),
            name,
            value: Json(value),
        };
        environments::validate_variable(&variable)?;
        if !store_env::change(tx, tenant, &variable, false).await? {
            return Err(Error::Conflict(
                "this environment already has 128 variables",
            ));
        }
    }
    Ok(())
}
