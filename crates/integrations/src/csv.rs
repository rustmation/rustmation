use std::{borrow::Cow, collections::HashSet, io, sync::Arc};

use async_trait::async_trait;
use csv::{ReaderBuilder, StringRecord, Terminator, WriterBuilder};
use futures_util::{TryStreamExt, stream};
use rustmation_db::{PgPool, Uuid, binary};
use rustmation_expr::render_string;
use rustmation_nodes::{
    Items, MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems, Registry,
};
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ITEM_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 256;
const FILE_LIMIT: &str = "CSV files are limited to 8 MiB";
const BINARY_EXPRESSION: &str = "{{ $json.binary.id }}";

struct ReadCsv(PgPool);
struct WriteCsv(PgPool);

pub fn register(registry: &mut Registry, pool: PgPool) {
    registry.register(Arc::new(ReadCsv(pool.clone())));
    registry.register(Arc::new(WriteCsv(pool)));
}

fn descriptor(
    kind: &'static str,
    name: &'static str,
    description: &'static str,
    icon: &'static str,
    fields: Vec<Value>,
) -> NodeDescriptor {
    NodeDescriptor {
        kind: kind.into(),
        display_name: name.into(),
        category: "Data".into(),
        description: description.into(),
        icon: icon.into(),
        inputs: vec![MAIN.into()],
        outputs: vec![MAIN.into()],
        dynamic_outputs: false,
        trigger: false,
        config_schema: json!({"fields": fields}),
        credentials: &[],
    }
}

fn delimiter_field() -> Value {
    json!({"name":"delimiter","label":"Delimiter","type":"select","default":",","options":[
        {"value":",","label":"Comma"},{"value":";","label":"Semicolon"},
        {"value":"\t","label":"Tab"},{"value":"|","label":"Pipe"}
    ]})
}

fn columns_field(required: bool) -> Value {
    json!({"name":"columns","label":"Columns (one per line)","type":"text","required":required})
}

fn delimiter(config: &Value) -> Result<u8, String> {
    match config.get("delimiter") {
        None => Ok(b','),
        Some(value) => match value.as_str().map(str::as_bytes) {
            Some([byte @ (b',' | b';' | b'\t' | b'|')]) => Ok(*byte),
            _ => Err("choose comma, semicolon, tab, or pipe as the delimiter".into()),
        },
    }
}

fn check_columns(columns: &[&str]) -> Result<(), String> {
    if columns.is_empty() || columns.len() > MAX_COLUMNS {
        return Err(format!("CSV requires between 1 and {MAX_COLUMNS} columns"));
    }
    let mut names = HashSet::new();
    if columns
        .iter()
        .any(|name| name.trim().is_empty() || !names.insert(name))
    {
        return Err("CSV column names must be nonempty and unique".into());
    }
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    #[default]
    Text,
    Binary,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ReadConfig {
    source: Source,
    text: String,
    binary_id: Option<String>,
    headerless: bool,
    columns: String,
}

#[async_trait]
impl Node for ReadCsv {
    fn descriptor(&self) -> NodeDescriptor {
        let mut columns = columns_field(true);
        columns["showIf"] = json!({"field":"headerless","values":[true]});
        descriptor(
            "core.readCsv",
            "Read CSV",
            "Read a CSV document as one item per row.",
            "file-spreadsheet",
            vec![
                json!({"name":"source","label":"Source","type":"select","default":"text","options":[
                    {"value":"text","label":"Text"},{"value":"binary","label":"Binary reference"}
                ]}),
                json!({"name":"text","label":"CSV text","type":"text","expression":true,"showIf":{"field":"source","values":["text"]}}),
                json!({"name":"binaryId","label":"Binary object ID","type":"string","expression":true,
                   "default":BINARY_EXPRESSION,"showIf":{"field":"source","values":["binary"]}}),
                delimiter_field(),
                json!({"name":"headerless","label":"File has no header row","type":"boolean","default":false}),
                columns,
            ],
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let config: ReadConfig = serde_json::from_value(ctx.config.clone())
            .map_err(|error| NodeError::Config(error.to_string()))?;
        let separator = delimiter(ctx.config).map_err(NodeError::Config)?;
        let columns = config.columns.lines().collect::<Vec<_>>();
        let headerless = config.headerless.then_some(columns.as_slice());
        if let Some(columns) = headerless {
            check_columns(columns).map_err(NodeError::Config)?;
        }
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut rows = Vec::new();
        let mut bytes_remaining = MAX_ITEM_BYTES;
        let mut errors = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let scope = scope.item(item, &items, index);
            let result = async {
                let document = match config.source {
                    Source::Text => render_string(&config.text, &scope)
                        .map_err(|error| error.to_string())?
                        .into_bytes(),
                    Source::Binary => {
                        let reference = config.binary_id.as_deref().unwrap_or(BINARY_EXPRESSION);
                        let id = Uuid::parse_str(
                            &render_string(reference, &scope).map_err(|error| error.to_string())?,
                        )
                        .map_err(|_| "invalid binary object ID")?;
                        let tenant = ctx.run.tenant_id.ok_or("tenant required")?;
                        read_binary(&self.0, tenant, id).await?
                    }
                };
                read_rows(
                    &document,
                    separator,
                    headerless,
                    MAX_ROWS - rows.len(),
                    bytes_remaining,
                )
            }
            .await;
            match result {
                Ok((mut data, size)) => {
                    bytes_remaining -= size;
                    rows.append(&mut data);
                }
                Err(error) => ctx.item_error(&mut errors, index, item, error)?,
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), rows)]),
            errors,
        ))
    }
}

async fn read_binary(pool: &PgPool, tenant: Uuid, id: Uuid) -> Result<Vec<u8>, String> {
    let Some(size) = binary::size(pool, tenant, id)
        .await
        .map_err(|error| error.to_string())?
    else {
        return Err("binary object not found".into());
    };
    let size = usize::try_from(size).map_err(|_| FILE_LIMIT)?;
    if size > MAX_FILE_BYTES {
        return Err(FILE_LIMIT.into());
    }
    let mut document = Vec::with_capacity(size);
    let mut chunks = binary::chunks(pool, tenant, id);
    while let Some(chunk) = chunks.try_next().await.map_err(|error| error.to_string())? {
        if document.len() + chunk.len() > size {
            return Err("binary object changed during the read".into());
        }
        document.extend_from_slice(&chunk);
    }
    if document.len() != size {
        return Err("binary object disappeared during the read".into());
    }
    Ok(document)
}

fn read_rows(
    document: &[u8],
    separator: u8,
    headerless: Option<&[&str]>,
    row_limit: usize,
    byte_limit: usize,
) -> Result<(Items, usize), String> {
    if document.len() > MAX_FILE_BYTES {
        return Err(FILE_LIMIT.into());
    }
    let text = std::str::from_utf8(document).map_err(|_| "CSV input must be UTF-8")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    check_quotes(text.as_bytes(), separator)?;
    let mut reader = ReaderBuilder::new()
        .has_headers(headerless.is_none())
        .delimiter(separator)
        .from_reader(text.as_bytes());
    let header = reader.headers().map_err(|error| error.to_string())?.clone();
    let names = match headerless {
        Some(columns) => columns.to_vec(),
        None => header.iter().collect(),
    };
    check_columns(&names)?;
    let mut rows = Vec::new();
    let mut record = StringRecord::new();
    let mut bytes = 0;
    while reader
        .read_record(&mut record)
        .map_err(|error| error.to_string())?
    {
        if record.len() != names.len() {
            return Err(format!(
                "CSV row has {} fields; expected {}",
                record.len(),
                names.len()
            ));
        }
        if rows.len() == row_limit {
            return Err(format!("Read CSV is limited to {MAX_ROWS} total rows"));
        }
        let row: Value = Value::Object(
            names
                .iter()
                .zip(&record)
                .map(|(name, value)| ((*name).to_owned(), Value::String(value.to_owned())))
                .collect(),
        );
        bytes += row.to_string().len() + 1;
        if bytes > byte_limit {
            return Err("Read CSV output exceeds 16 MiB".into());
        }
        rows.push(row);
    }
    Ok((rows, bytes))
}

// The CSV library accepts stray quotes. Reject them before it decodes records.
fn check_quotes(document: &[u8], separator: u8) -> Result<(), String> {
    enum Field {
        Start,
        Plain,
        Quoted,
        Closed,
    }
    let mut field = Field::Start;
    for (offset, &byte) in document.iter().enumerate() {
        field = match (field, byte) {
            (Field::Start | Field::Closed, b'"') => Field::Quoted,
            (Field::Quoted, b'"') => Field::Closed,
            (Field::Quoted, _) => Field::Quoted,
            (_, byte) if byte == separator || matches!(byte, b'\r' | b'\n') => Field::Start,
            (Field::Plain, b'"') | (Field::Closed, _) => {
                return Err(format!("invalid quote at CSV byte {}", offset + 1));
            }
            (Field::Start | Field::Plain, _) => Field::Plain,
        };
    }
    if matches!(field, Field::Quoted) {
        return Err("unterminated quoted CSV field".into());
    }
    Ok(())
}

#[async_trait]
impl Node for WriteCsv {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.writeCsv",
            "Write CSV",
            "Write items to a CSV binary object.",
            "file-output",
            vec![columns_field(true), delimiter_field()],
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let columns = ctx.config["columns"]
            .as_str()
            .unwrap_or_default()
            .lines()
            .collect::<Vec<_>>();
        check_columns(&columns).map_err(NodeError::Config)?;
        let separator = delimiter(ctx.config).map_err(NodeError::Config)?;
        let tenant = ctx
            .run
            .tenant_id
            .ok_or_else(|| NodeError::Execution("tenant required".into()))?;
        let run = Uuid::parse_str(ctx.run.run_id)
            .map_err(|_| NodeError::Execution("execution ID required".into()))?;
        let document =
            write_rows(&ctx.take_main(), &columns, separator).map_err(NodeError::Execution)?;
        let saved = binary::write(&self.0, tenant, run, stream::iter([Ok(document.into())]))
            .await
            .map_err(|error| NodeError::Execution(error.to_string()))?;
        Ok(NodeResult::main(vec![json!({"binary": saved})]))
    }
}

#[derive(Default)]
struct CsvBuffer(Vec<u8>);

impl io::Write for CsvBuffer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.0.len() + data.len() > MAX_FILE_BYTES {
            return Err(io::Error::other(FILE_LIMIT));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_rows(items: &[Value], columns: &[&str], separator: u8) -> Result<Vec<u8>, String> {
    if items.len() > MAX_ROWS {
        return Err(format!("Write CSV accepts at most {MAX_ROWS} rows"));
    }
    let mut writer = WriterBuilder::new()
        .delimiter(separator)
        .terminator(Terminator::CRLF)
        .from_writer(CsvBuffer::default());
    writer
        .write_record(columns)
        .map_err(|error| error.to_string())?;
    for item in items {
        let cells = columns.iter().map(|column| match item.get(*column) {
            None | Some(Value::Null) => Cow::Borrowed(b"".as_slice()),
            Some(Value::String(value)) => Cow::Borrowed(value.as_bytes()),
            Some(value) => Cow::Owned(value.to_string().into_bytes()),
        });
        writer
            .write_record(cells)
            .map_err(|error| error.to_string())?;
    }
    writer
        .into_inner()
        .map(|buffer| buffer.0)
        .map_err(|error| error.error().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_text_without_inferring_types() {
        let rows = vec![json!({"sku":"0017","name":"Äpfel; \"large\"\nfresh","empty":""})];
        let csv = write_rows(&rows, &["sku", "name", "empty"], b';').unwrap();
        assert!(csv.starts_with(b"sku;name;empty\r\n"));
        assert_eq!(
            read_rows(&csv, b';', None, MAX_ROWS, MAX_ITEM_BYTES)
                .unwrap()
                .0,
            rows
        );
    }

    #[test]
    fn reads_headerless_files_and_rejects_bad_documents() {
        assert_eq!(
            read_rows(
                b"007|text\n",
                b'|',
                Some(&["id", "value"]),
                MAX_ROWS,
                MAX_ITEM_BYTES
            )
            .unwrap()
            .0,
            [json!({"id":"007","value":"text"})]
        );
        for invalid in [
            b"key,key\n1,2".as_slice(),
            b"key\n1,2",
            b"key\n\"no end",
            b"key\n\xff",
            b"key\nb\"ad",
            b"key\n\"closed\"bad",
        ] {
            assert!(read_rows(invalid, b',', None, MAX_ROWS, MAX_ITEM_BYTES).is_err());
        }
        assert!(
            read_rows(
                &vec![b'a'; MAX_FILE_BYTES + 1],
                b',',
                None,
                MAX_ROWS,
                MAX_ITEM_BYTES
            )
            .is_err()
        );
        assert!(read_rows(b"key\n1\n2", b',', None, 1, MAX_ITEM_BYTES).is_err());
        assert!(read_rows(b"key\n1", b',', None, MAX_ROWS, 1).is_err());
        assert!(
            write_rows(
                &[json!({"key": "x".repeat(MAX_FILE_BYTES)})],
                &["key"],
                b','
            )
            .is_err()
        );
    }
}
