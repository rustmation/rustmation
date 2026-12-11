use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt, stream};
use rustmation_expr::{Scope, is_template, render, render_string};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::descriptor;
use crate::{
    MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems,
    binary::BinaryStore,
    util::{config, schema},
};

const REFERENCE: &str = "{{ $json.binary.id }}";
const TEXT: &str = "{{ $json.text }}";
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 10 * MAX_FILE_BYTES;
const FILE_LIMIT: &str = "UTF-8 text files are limited to 1 MiB";

pub(super) struct TextFile(pub Option<Arc<dyn BinaryStore>>);

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    operation: Operation,
    binary_id: Option<String>,
    text: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Operation {
    #[default]
    Read,
    Write,
}

#[async_trait]
impl Node for TextFile {
    fn descriptor(&self) -> NodeDescriptor {
        let field = |key, label, kind, value, operation| {
            schema::show_if(
                schema::with(
                    schema::with(schema::field(key, label, kind), "expression", json!(true)),
                    "default",
                    json!(value),
                ),
                "operation",
                &[operation],
            )
        };
        descriptor(
            "core.textFile",
            "UTF-8 Text File",
            "Data",
            "Convert between UTF-8 text and a run-scoped file reference.",
            "file",
            schema::form(vec![
                schema::select(
                    "operation",
                    "Operation",
                    &[("read", "Read"), ("write", "Write")],
                    "read",
                ),
                field("binaryId", "Binary object ID", "string", REFERENCE, "read"),
                field("text", "Text", "text", TEXT, "write"),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let config: Config = config(ctx.config)?;
        let store = self.0.as_deref().ok_or_else(|| {
            NodeError::Execution("UTF-8 Text File requires binary storage".into())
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
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let mut output_bytes = 2;
        for (index, item) in items.iter().enumerate() {
            let item_scope = scope.item(item, &items, index);
            let result = match config.operation {
                Operation::Read => {
                    read(
                        store,
                        tenant,
                        config.binary_id.as_deref().unwrap_or(REFERENCE),
                        &item_scope,
                    )
                    .await
                }
                Operation::Write => {
                    write(
                        store,
                        tenant,
                        run,
                        config.text.as_deref().unwrap_or(TEXT),
                        &item_scope,
                    )
                    .await
                }
            };
            match result {
                Ok(item) => {
                    let size = super::parsers::serialized_size(&item).map_err(|_| {
                        NodeError::Execution("could not encode text file output".into())
                    })?;
                    output_bytes += size + usize::from(!output.is_empty());
                    if output_bytes > MAX_OUTPUT_BYTES {
                        return Err(NodeError::Execution(
                            "text file output exceeds 10 MiB".into(),
                        ));
                    }
                    output.push(item);
                }
                Err(error) => ctx.item_error(&mut errors, index, item, error)?,
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), output)]),
            errors,
        ))
    }
}

async fn read(
    store: &dyn BinaryStore,
    tenant: Uuid,
    reference: &str,
    scope: &Scope<'_>,
) -> Result<Value, String> {
    let id = render_string(reference, scope)
        .map_err(|error| error.to_string())?
        .parse()
        .map_err(|_| "invalid binary object ID")?;
    let (size, mut chunks) = store.read(tenant, id).await?;
    let length = usize::try_from(size).map_err(|_| FILE_LIMIT)?;
    if length > MAX_FILE_BYTES {
        return Err(FILE_LIMIT.into());
    }
    let mut buffer = Vec::with_capacity(length);
    while let Some(chunk) = chunks.try_next().await? {
        if buffer.len() + chunk.len() > MAX_FILE_BYTES {
            return Err(FILE_LIMIT.into());
        }
        buffer.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(&buffer).map_err(|_| "file is not valid UTF-8")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Ok(json!({"text": text}))
}

async fn write(
    store: &dyn BinaryStore,
    tenant: Uuid,
    run: Uuid,
    template: &str,
    scope: &Scope<'_>,
) -> Result<Value, String> {
    let text = if is_template(template) {
        match render(template, scope).map_err(|error| error.to_string())? {
            Value::String(text) => text,
            _ => return Err("Text expression must resolve to a string".into()),
        }
    } else {
        template.to_owned()
    };
    if text.len() > MAX_FILE_BYTES {
        return Err(FILE_LIMIT.into());
    }
    let length = text.len() as u64;
    let source = stream::iter([Ok(Bytes::from(text))]).boxed();
    let binary = store.write(tenant, run, Some(length), source).await?;
    Ok(json!({"binary": binary}))
}
