use async_trait::async_trait;
use rand::{SeedableRng, rngs::ChaCha12Rng};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::{descriptor, parsers::serialized_size};
use crate::{
    MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult,
    util::{config, schema, set_path},
};

mod generators;
#[cfg(test)]
mod tests;

const DEFAULT_COUNT: usize = 1;
const MAX_ITEMS: usize = 10_000;
const MAX_FIELDS: usize = 32;
const MAX_FIELD_BYTES: usize = 128;
const MAX_FIELD_DEPTH: usize = 8;
const MAX_SEED_BYTES: usize = 128;
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

pub struct Faker;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    #[default]
    Generate,
    Enrich,
}

#[derive(Deserialize)]
#[serde(default)]
struct RawConfig {
    mode: Mode,
    count: Value,
    seed: String,
    fields: Vec<RawField>,
}

impl Default for RawConfig {
    fn default() -> Self {
        Self {
            mode: Mode::Generate,
            count: json!(DEFAULT_COUNT),
            seed: String::new(),
            fields: default_fields(),
        }
    }
}

#[derive(Deserialize, Serialize)]
struct RawField {
    name: String,
    generator: String,
    #[serde(flatten)]
    options: Map<String, Value>,
}

fn default_fields() -> Vec<RawField> {
    [("id", "uuid"), ("name", "fullName"), ("email", "email")]
        .into_iter()
        .map(|(name, generator)| RawField {
            name: name.into(),
            generator: generator.into(),
            options: Map::new(),
        })
        .collect()
}

enum Generation {
    Records(usize),
    Enrich,
}

struct Config {
    generation: Generation,
    seed: String,
    fields: Vec<(String, generators::Generator)>,
}

impl Config {
    fn parse(value: &Value) -> Result<Self, NodeError> {
        let raw: RawConfig = config(value)?;
        let generation = match raw.mode {
            Mode::Generate => Generation::Records(
                raw.count
                    .as_u64()
                    .and_then(|count| usize::try_from(count).ok())
                    .filter(|count| (1..=MAX_ITEMS).contains(count))
                    .ok_or_else(|| {
                        NodeError::Config(format!("count must be an integer from 1 to {MAX_ITEMS}"))
                    })?,
            ),
            Mode::Enrich => Generation::Enrich,
        };
        if raw.seed.len() > MAX_SEED_BYTES {
            return Err(NodeError::Config(format!(
                "seed exceeds {MAX_SEED_BYTES} UTF-8 bytes"
            )));
        }
        if !(1..=MAX_FIELDS).contains(&raw.fields.len()) {
            return Err(NodeError::Config(format!(
                "configure 1 to {MAX_FIELDS} generated fields"
            )));
        }

        let mut fields: Vec<(String, generators::Generator)> = Vec::with_capacity(raw.fields.len());
        for field in raw.fields {
            let name = field.name;
            if name.len() > MAX_FIELD_BYTES
                || name.split('.').count() > MAX_FIELD_DEPTH
                || name.split('.').any(|part| part.trim().is_empty())
            {
                return Err(NodeError::Config(format!(
                    "field paths must have 1–{MAX_FIELD_DEPTH} non-blank segments and at most {MAX_FIELD_BYTES} UTF-8 bytes"
                )));
            }
            if let Some((other, _)) = fields.iter().find(|(other, _)| {
                name == *other || is_child_path(&name, other) || is_child_path(other, &name)
            }) {
                return Err(NodeError::Config(format!(
                    "field paths `{name}` and `{other}` overlap"
                )));
            }
            let generator = generators::compile(&field.generator, field.options)
                .map_err(|error| NodeError::Config(format!("field `{name}`: {error}")))?;
            fields.push((name, generator));
        }
        Ok(Self {
            generation,
            seed: raw.seed,
            fields,
        })
    }

    fn rng(&self, run_id: &str, node_id: &str) -> ChaCha12Rng {
        let mut digest = Sha256::new();
        if self.seed.trim().is_empty() {
            digest.update(b"rustmation/faker/run\0");
            digest.update((run_id.len() as u64).to_le_bytes());
            digest.update(run_id.as_bytes());
            digest.update(node_id.as_bytes());
        } else {
            digest.update(b"rustmation/faker/seed\0");
            digest.update(self.seed.as_bytes());
        }
        ChaCha12Rng::from_seed(digest.finalize().into())
    }
}

fn is_child_path(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|suffix| suffix.starts_with('.'))
}

#[async_trait]
impl Node for Faker {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.faker",
            "Faker",
            "Data",
            "Generate typed sample records or fill fields on incoming items.",
            "shuffle",
            schema::form(vec![
                schema::select(
                    "mode",
                    "Mode",
                    &[("generate", "Generate records"), ("enrich", "Enrich input")],
                    "generate",
                ),
                schema::show_if(
                    schema::with(
                        schema::field("count", "Record count (1–10,000)", "number"),
                        "default",
                        json!(DEFAULT_COUNT),
                    ),
                    "mode",
                    &["generate"],
                ),
                schema::with(
                    schema::field("seed", "Seed (optional)", "string"),
                    "placeholder",
                    json!("Use the same seed to repeat values"),
                ),
                json!({
                    "name": "fields",
                    "label": "Generated fields",
                    "type": "fakerFields",
                    "default": default_fields(),
                    "maxFields": MAX_FIELDS,
                    "generators": generators::catalog(),
                }),
            ]),
        )
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        Config::parse(value)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg = Config::parse(ctx.config)?;
        let input = ctx.take_main();
        if input.is_empty() {
            return Ok(NodeResult::main(Vec::new()));
        }
        let enrich = matches!(cfg.generation, Generation::Enrich);
        let (count, mut input) = match cfg.generation {
            Generation::Records(count) => {
                drop(input);
                (count, Vec::new().into_iter())
            }
            Generation::Enrich if input.len() <= MAX_ITEMS => (input.len(), input.into_iter()),
            Generation::Enrich => {
                return Err(NodeError::Execution(format!(
                    "Faker can enrich at most {MAX_ITEMS} items"
                )));
            }
        };

        let mut rng = cfg.rng(ctx.run.run_id, ctx.node_id);
        let mut output = Vec::with_capacity(count);
        let mut bytes = 2;
        let mut sources = ctx.output_sources();
        for index in 0..count {
            tokio::task::consume_budget().await;
            if ctx.cancellation.is_cancelled() {
                return Err(NodeError::Execution("Faker execution cancelled".into()));
            }
            let mut item = match input.next() {
                Some(Value::Object(item)) => item,
                _ => Map::new(),
            };
            for (name, generator) in &cfg.fields {
                set_path(&mut item, name, generator.generate(&mut rng));
            }
            let item = Value::Object(item);
            bytes += serialized_size(&item)
                .map_err(|error| NodeError::Execution(error.to_string()))?
                + usize::from(index != 0);
            if bytes > MAX_OUTPUT_BYTES {
                return Err(NodeError::Execution("Faker output exceeds 16 MiB".into()));
            }
            output.push(item);
            if enrich {
                sources.record(MAIN, (0, index), None);
            }
        }
        ctx.record_sources(sources);
        Ok(NodeResult::main(output))
    }
}
