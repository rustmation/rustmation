mod css;
mod html;
mod json;
mod xml;
mod yaml;

#[cfg(test)]
mod tests;

use std::{
    io,
    sync::{Arc, LazyLock},
};

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use wormation_expr::{is_template, render};

use super::descriptor;
use crate::{
    MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems, Registry,
    util::schema,
};

const MAX_TEXT_BYTES: usize = 1024 * 1024;
pub(super) const MAX_DEPTH: usize = 64;
pub(super) const MAX_ENTRIES: usize = 50_000;
pub(super) const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
pub(super) const DEPTH_ERROR: &str = "document exceeds 64 levels of nesting";
pub(super) const ENTRY_ERROR: &str = "document exceeds 50,000 structural entries";

type ParseResult<T = Value> = Result<T, String>;
type ParseFn = fn(&str) -> ParseResult;

pub(super) static PARSE_SLOTS: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(std::thread::available_parallelism().map_or(1, usize::from)));

struct ParserNode {
    kind: &'static str,
    title: &'static str,
    format: &'static str,
    icon: &'static str,
    parser: Parser,
}

enum Parser {
    Document(ParseFn),
    Xml,
}

pub(super) fn register(registry: &mut Registry) {
    for (kind, title, format, icon, parser) in [
        (
            "core.parseJson",
            "Parse JSON",
            "JSON",
            "file-json",
            Parser::Document(json::parse),
        ),
        (
            "core.parseYaml",
            "Parse YAML",
            "YAML",
            "list-tree",
            Parser::Document(yaml::parse),
        ),
        ("core.parseXml", "Parse XML", "XML", "code-xml", Parser::Xml),
        (
            "core.parseHtml",
            "Parse HTML",
            "HTML",
            "file-code",
            Parser::Document(html::parse),
        ),
        (
            "core.parseCss",
            "Parse CSS",
            "CSS",
            "paintbrush",
            Parser::Document(css::parse),
        ),
    ] {
        registry.register(Arc::new(ParserNode {
            kind,
            title,
            format,
            icon,
            parser,
        }));
    }
}

#[async_trait]
impl Node for ParserNode {
    fn descriptor(&self) -> NodeDescriptor {
        let mut fields = vec![schema::with(
            schema::field("text", "Text", "text"),
            "expression",
            Value::Bool(true),
        )];
        if matches!(self.parser, Parser::Xml) {
            fields.push(schema::select(
                "outputFormat",
                "Output format",
                &[("values", "Values"), ("tree", "DOM tree")],
                "values",
            ));
        }
        let mut node = descriptor(
            self.kind,
            self.title,
            "Data",
            "",
            self.icon,
            schema::form(fields),
        );
        node.description = format!("Parse {} text into the parsed field.", self.format).into();
        node
    }

    fn check_config(&self, config: &Value) -> Result<(), String> {
        self.parser_for(config).map(|_| ()).map_err(str::to_owned)
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let template = ctx
            .config
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| NodeError::Config("set the Text field to a string".into()))?;
        let parse = self
            .parser_for(ctx.config)
            .map_err(|error| NodeError::Config(error.into()))?;
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let mut output_bytes = 2; // Array brackets.
        for (index, item) in items.iter().enumerate() {
            let item_scope = scope.item(item, &items, index);
            let result = tokio::select! {
                biased;
                _ = ctx.cancellation.cancelled() => return Err(NodeError::Execution("parsing cancelled".into())),
                result = Self::parse_item(parse, template, &item_scope) => result,
            };
            match result {
                Ok((result, bytes)) => {
                    output_bytes += bytes + usize::from(!output.is_empty());
                    if output_bytes > MAX_OUTPUT_BYTES {
                        return Err(NodeError::Execution("parser output exceeds 16 MiB".into()));
                    }
                    output.push(result);
                }
                Err(error) => ctx.item_error(
                    &mut errors,
                    index,
                    item,
                    format!("{}: {error}", self.format),
                )?,
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), output)]),
            errors,
        ))
    }
}

impl ParserNode {
    fn parser_for(&self, config: &Value) -> Result<ParseFn, &'static str> {
        match self.parser {
            Parser::Document(parse) => Ok(parse),
            Parser::Xml => {
                let format = config
                    .get("outputFormat")
                    .map_or(Some("values"), Value::as_str);
                match format {
                    Some("values") => Ok(xml::parse_values),
                    Some("tree") => Ok(xml::parse_tree),
                    _ => Err("set Output format to Values or DOM tree"),
                }
            }
        }
    }

    async fn parse_item(
        parse: ParseFn,
        template: &str,
        scope: &wormation_expr::Scope<'_>,
    ) -> ParseResult<(Value, usize)> {
        let permit = PARSE_SLOTS
            .acquire()
            .await
            .expect("parse semaphore is never closed");
        let text = if is_template(template) {
            match render(template, scope).map_err(|_| "could not evaluate Text expression")? {
                Value::String(text) => text,
                _ => return Err("Text expression must resolve to a string".into()),
            }
        } else {
            check_text_size(template)?;
            template.to_owned()
        };
        check_text_size(&text)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let value = parse(text.strip_prefix('\u{feff}').unwrap_or(&text))?;
            let item = object([("parsed", value)]);
            let size = serialized_size(&item).map_err(|_| "could not encode parsed document")?;
            Ok((item, size))
        })
        .await
        .map_err(|_| "document parser failed".to_owned())?
    }
}

pub(super) fn check_text_size(text: &str) -> ParseResult<()> {
    if text.len() > MAX_TEXT_BYTES {
        return Err("text exceeds 1 MiB".into());
    }
    Ok(())
}

#[derive(Default)]
struct SerializedSize(usize);

pub(super) fn serialized_size(value: &Value) -> Result<usize, serde_json::Error> {
    let mut size = SerializedSize::default();
    serde_json::to_writer(&mut size, value)?;
    Ok(size.0)
}

impl io::Write for SerializedSize {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn check_depth(depth: usize) -> Result<(), &'static str> {
    if depth > MAX_DEPTH {
        return Err(DEPTH_ERROR);
    }
    Ok(())
}

#[derive(Default)]
struct Entries(usize);

impl Entries {
    fn add(&mut self, count: usize) -> Result<(), &'static str> {
        self.0 += count;
        if self.0 > MAX_ENTRIES {
            return Err(ENTRY_ERROR);
        }
        Ok(())
    }
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

// An inherited XML namespace or reconstructed HTML formatting element can
// repeat the same source string many times. Bound those copies before allocating.
#[derive(Default)]
struct MarkupBudget(usize);

impl MarkupBudget {
    fn charge(&mut self, bytes: usize) -> ParseResult<()> {
        self.0 += bytes;
        if self.0 > MAX_OUTPUT_BYTES {
            return Err("expanded markup text exceeds 16 MiB".into());
        }
        Ok(())
    }

    fn element(
        &mut self,
        name: &str,
        namespace: Option<&str>,
        attributes: Vec<Value>,
        children: Vec<Value>,
    ) -> ParseResult {
        self.charge(name.len() + namespace.map_or(0, str::len))?;
        Ok(object([
            ("type", "element".into()),
            ("name", name.into()),
            ("namespace", Value::from(namespace)),
            ("attributes", Value::Array(attributes)),
            ("children", Value::Array(children)),
        ]))
    }

    fn attribute(&mut self, name: &str, namespace: Option<&str>, value: &str) -> ParseResult {
        self.charge(name.len() + namespace.map_or(0, str::len) + value.len())?;
        Ok(json!({ "name": name, "namespace": namespace, "value": value }))
    }

    fn text(&mut self, text: &str) -> ParseResult {
        self.charge(text.len())?;
        Ok(json!({ "type": "text", "value": text }))
    }
}
