use std::sync::Arc;

use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;
use wormation_expr::{Scope, is_template, render, render_string};

use super::{descriptor, parsers};
use crate::{
    MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems,
    binary::BinaryStore,
    util::{config, schema},
};

const REFERENCE: &str = "{{ $json.binary.id }}";
const VALUE: &str = "{{ $json }}";
const BASE64: &str = "{{ $json.base64 }}";
const MAX_BINARY_BYTES: usize = 1024 * 1024;
const MAX_ENCODED_BYTES: usize = MAX_BINARY_BYTES.div_ceil(3) * 4;
const BINARY_LIMIT: &str = "binary data exceeds 1 MiB";
const ENCODED_LIMIT: &str = "Base64 input exceeds 1,398,104 bytes";
const JSON_SHAPE: &str = "JSON must be an object or an array of objects";

pub(super) struct FileConversion(pub Option<Arc<dyn BinaryStore>>);

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    operation: Operation,
    binary_id: Option<String>,
    value: Option<Value>,
    base64: Option<String>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Operation {
    #[default]
    ReadJson,
    WriteJson,
    EncodeBase64,
    DecodeBase64,
}

#[async_trait]
impl Node for FileConversion {
    fn descriptor(&self) -> NodeDescriptor {
        let field = |key, label, kind, value, operations: &[&str]| {
            schema::show_if(
                schema::with(
                    schema::with(schema::field(key, label, kind), "expression", json!(true)),
                    "default",
                    json!(value),
                ),
                "operation",
                operations,
            )
        };
        descriptor(
            "core.fileConvert",
            "JSON and Base64 File",
            "Data",
            "Read and write JSON documents and convert arbitrary file bytes to and from Base64.",
            "file-digit",
            schema::form(vec![
                schema::select(
                    "operation",
                    "Operation",
                    &[
                        ("readJson", "Read JSON"),
                        ("writeJson", "Write JSON"),
                        ("encodeBase64", "Encode Base64"),
                        ("decodeBase64", "Decode Base64"),
                    ],
                    "readJson",
                ),
                field(
                    "binaryId",
                    "Binary object ID",
                    "string",
                    REFERENCE,
                    &["readJson", "encodeBase64"],
                ),
                field("value", "JSON value", "code", VALUE, &["writeJson"]),
                field("base64", "Base64", "text", BASE64, &["decodeBase64"]),
            ]),
        )
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        config::<Config>(value)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let config: Config = config(ctx.config)?;
        let store = self.0.as_deref().ok_or_else(|| {
            NodeError::Execution("JSON and Base64 File requires binary storage".into())
        })?;
        let tenant = ctx
            .run
            .tenant_id
            .ok_or_else(|| NodeError::Execution("tenant required".into()))?;
        let run = ctx
            .run
            .run_id
            .parse()
            .map_err(|_| NodeError::Execution("execution ID required".into()))?;
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut sources = ctx.output_sources();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let mut output_bytes = 2;
        for (index, item) in items.iter().enumerate() {
            let item_scope = scope.item(item, &items, index);
            match config.convert(store, tenant, run, item, &item_scope).await {
                Ok(item) => {
                    let size = parsers::serialized_size(&item).map_err(|_| {
                        NodeError::Execution("could not encode file conversion output".into())
                    })?;
                    output_bytes += size + usize::from(!output.is_empty());
                    if output_bytes > parsers::MAX_OUTPUT_BYTES {
                        return Err(NodeError::Execution(
                            "file conversion output exceeds 16 MiB".into(),
                        ));
                    }
                    sources.record(MAIN, (0, index), None);
                    output.push(item);
                }
                Err(error) => ctx.item_error(&mut errors, index, item, error)?,
            }
        }
        ctx.record_sources(sources);
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), output)]),
            errors,
        ))
    }
}

impl Config {
    async fn convert(
        &self,
        store: &dyn BinaryStore,
        tenant: Uuid,
        run: Uuid,
        item: &Value,
        scope: &Scope<'_>,
    ) -> Result<Value, String> {
        let bytes = match self.operation {
            Operation::ReadJson | Operation::EncodeBase64 => {
                let id = render_string(self.binary_id.as_deref().unwrap_or(REFERENCE), scope)
                    .map_err(|error| error.to_string())?
                    .parse()
                    .map_err(|_| "invalid binary object ID")?;
                let (limit, message) = if matches!(self.operation, Operation::ReadJson) {
                    (parsers::MAX_TEXT_BYTES, "JSON file exceeds 1 MiB")
                } else {
                    (MAX_BINARY_BYTES, BINARY_LIMIT)
                };
                let (size, mut chunks) = store.read_in_run(tenant, run, id).await?;
                let size = usize::try_from(size).map_err(|_| message)?;
                if size > limit {
                    return Err(message.into());
                }
                let mut bytes = Vec::with_capacity(size);
                while let Some(chunk) = chunks.try_next().await? {
                    if chunk.len() > limit - bytes.len() {
                        return Err(message.into());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                return match self.operation {
                    Operation::ReadJson => {
                        let text = std::str::from_utf8(&bytes)
                            .map_err(|_| "JSON file is not valid UTF-8")?;
                        let value =
                            parsers::parse_json(text.strip_prefix('\u{feff}').unwrap_or(text))?;
                        check_json_shape(&value)?;
                        Ok(json!({"value": value}))
                    }
                    _ => Ok(json!({"base64": STANDARD.encode(bytes)})),
                };
            }
            Operation::WriteJson => {
                let rendered;
                let value = match &self.value {
                    None => item,
                    Some(Value::String(template)) if template.trim() == VALUE => item,
                    Some(Value::String(template)) if template.trim_start().starts_with("{{") => {
                        rendered = render(template, scope).map_err(|error| error.to_string())?;
                        &rendered
                    }
                    Some(Value::String(text)) => {
                        rendered = parsers::parse_json(text)?;
                        &rendered
                    }
                    Some(value) => value,
                };
                check_json_shape(value)?;
                parsers::write_json(value)?.into_bytes()
            }
            Operation::DecodeBase64 => {
                let source = self.base64.as_deref().unwrap_or(BASE64);
                let rendered;
                let encoded = if source.trim() == BASE64 {
                    // This default carries more than the expression value limit after encoding.
                    item["base64"]
                        .as_str()
                        .ok_or("Base64 field must be a string")?
                } else if is_template(source) {
                    rendered = render(source, scope).map_err(|error| error.to_string())?;
                    rendered
                        .as_str()
                        .ok_or("Base64 expression must resolve to a string")?
                } else {
                    source
                };
                if encoded.len() > MAX_ENCODED_BYTES {
                    return Err(ENCODED_LIMIT.into());
                }
                let bytes = STANDARD
                    .decode(encoded)
                    .map_err(|_| "invalid Base64 data")?;
                if bytes.len() > MAX_BINARY_BYTES {
                    return Err(BINARY_LIMIT.into());
                }
                bytes
            }
        };
        let size = bytes.len() as u64;
        let stream = stream::iter([Ok(Bytes::from(bytes))]).boxed();
        let binary = store.write(tenant, run, Some(size), stream).await?;
        Ok(json!({"binary": binary}))
    }
}

fn check_json_shape(value: &Value) -> Result<(), String> {
    if value.is_object()
        || value
            .as_array()
            .is_some_and(|rows| rows.iter().all(Value::is_object))
    {
        Ok(())
    } else {
        Err(JSON_SHAPE.into())
    }
}
