use std::sync::Arc;

use async_trait::async_trait;
use rustmation_expr::{Scope, is_template, render, render_string};
use scraper::{Html, Selector};
use serde::Deserialize;
use serde_json::{Value, json};
use url::{ParseError, Url};

use super::{descriptor, parsers};
use crate::{
    MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems, Registry,
    util::{config, schema},
};

#[cfg(test)]
mod tests;

const BODY: &str = "{{ $json.body }}";
const MAX_MATCHES: usize = 1_000;
const MAX_MATCH_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINK_BYTES: usize = 2048;
const MAX_SELECTOR_BYTES: usize = 512;

#[derive(Clone, Copy)]
enum HtmlTransform {
    Extract,
    Markdown,
}

pub(super) fn register(registry: &mut Registry) {
    registry.register(Arc::new(HtmlTransform::Extract));
    registry.register(Arc::new(HtmlTransform::Markdown));
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ResultType {
    #[default]
    Text,
    Html,
    Attribute,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    html: Option<String>,
    source_url: String,
    selector: String,
    result_type: ResultType,
    attribute: String,
}

impl Config {
    fn selector(&self) -> Result<Selector, String> {
        if self.selector.is_empty() || self.selector.len() > MAX_SELECTOR_BYTES {
            return Err("CSS selector must be 1–512 bytes".into());
        }
        if matches!(self.result_type, ResultType::Attribute) && self.attribute.trim().is_empty() {
            return Err("select an HTML attribute to extract".into());
        }
        Selector::parse(&self.selector).map_err(|error| format!("invalid CSS selector: {error}"))
    }

    fn source(&self, scope: &Scope<'_>) -> Result<Option<Url>, String> {
        let value = render_string(&self.source_url, scope).map_err(|error| error.to_string())?;
        if value.trim().is_empty() {
            return Ok(None);
        }
        let url = Url::parse(value.trim()).map_err(|_| "invalid source URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.as_str().len() > MAX_LINK_BYTES
        {
            return Err(
                "source URL must be an HTTP(S) URL of at most 2,048 bytes without user information"
                    .into(),
            );
        }
        Ok(Some(url))
    }
}

#[async_trait]
impl Node for HtmlTransform {
    fn descriptor(&self) -> NodeDescriptor {
        let expression = |name, label, kind| {
            schema::with(schema::field(name, label, kind), "expression", json!(true))
        };
        let mut fields = vec![
            schema::with(expression("html", "HTML", "text"), "default", json!(BODY)),
            expression("sourceUrl", "Source URL (optional)", "string"),
        ];
        let (kind, name, description, icon) = match self {
            Self::Extract => {
                fields.extend([
                    schema::with(
                        schema::field("selector", "CSS selector", "string"),
                        "required",
                        json!(true),
                    ),
                    schema::select(
                        "resultType",
                        "Extract",
                        &[
                            ("text", "Text"),
                            ("html", "Outer HTML"),
                            ("attribute", "Attribute"),
                        ],
                        "text",
                    ),
                    schema::show_if(
                        schema::field("attribute", "Attribute name", "string"),
                        "resultType",
                        &["attribute"],
                    ),
                ]);
                (
                    "core.extractHtml",
                    "Extract HTML",
                    "Extract text, markup or attributes with a CSS selector.",
                    "list-filter",
                )
            }
            Self::Markdown => (
                "core.htmlToMarkdown",
                "HTML to Markdown",
                "Convert an HTML document or fragment to Markdown.",
                "book-text",
            ),
        };
        descriptor(kind, name, "Data", description, icon, schema::form(fields))
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        let cfg: Config = config(value).map_err(|error| error.to_string())?;
        if matches!(self, Self::Extract) {
            cfg.selector()?;
        }
        Ok(())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        let selector = match self {
            Self::Extract => Some(Arc::new(cfg.selector().map_err(NodeError::Config)?)),
            Self::Markdown => None,
        };
        let attribute = cfg.attribute.trim().to_ascii_lowercase();
        let template = cfg.html.as_deref().unwrap_or(BODY);
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let mut output_bytes = 2;
        for (index, item) in items.iter().enumerate() {
            let item_scope = scope.item(item, &items, index);
            let transform = async {
                let permit = parsers::PARSE_SLOTS
                    .acquire()
                    .await
                    .expect("parse semaphore is never closed");
                let source = cfg.source(&item_scope)?;
                let text = if is_template(template) {
                    match render(template, &item_scope).map_err(|error| error.to_string())? {
                        Value::String(text) => text,
                        _ => return Err("HTML expression must resolve to a string".to_owned()),
                    }
                } else {
                    parsers::check_text_size(template)?;
                    template.to_owned()
                };
                parsers::check_text_size(&text)?;
                let selector = selector.clone();
                let attribute = attribute.clone();
                let result_type = cfg.result_type;
                tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    let document = parse(&text)?;
                    let mut output = match selector.as_deref() {
                        Some(selector) => json!({"matches": extract(&document, selector, result_type, &attribute, source.as_ref())?}),
                        None => json!({"markdown": markdown(document, source.as_ref())?}),
                    };
                    if let Some(source) = source {
                        output["sourceUrl"] = json!(source.as_str());
                    }
                    Ok::<_, String>(output)
                }).await.map_err(|_| "HTML transform failed".to_owned())?
            };
            let result = tokio::select! {
                biased;
                _ = ctx.cancellation.cancelled() => return Err(NodeError::Execution("HTML transform cancelled".into())),
                result = transform => result,
            };
            match result {
                Ok(item) => {
                    let size = parsers::serialized_size(&item).map_err(|_| {
                        NodeError::Execution("could not encode transformed HTML".into())
                    })?;
                    output_bytes += size + usize::from(!output.is_empty());
                    if output_bytes > parsers::MAX_OUTPUT_BYTES {
                        return Err(NodeError::Execution(
                            "HTML transform output exceeds 16 MiB".into(),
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

fn parse(text: &str) -> Result<Html, String> {
    let document = Html::parse_document(text.strip_prefix('\u{feff}').unwrap_or(text));
    if document.tree.nodes().take(parsers::MAX_ENTRIES + 1).count() > parsers::MAX_ENTRIES {
        return Err(parsers::ENTRY_ERROR.into());
    }
    if document
        .tree
        .nodes()
        .any(|node| node.ancestors().take(parsers::MAX_DEPTH + 1).count() > parsers::MAX_DEPTH)
    {
        return Err(parsers::DEPTH_ERROR.into());
    }
    Ok(document)
}

fn extract(
    document: &Html,
    selector: &Selector,
    result_type: ResultType,
    attribute: &str,
    source: Option<&Url>,
) -> Result<Vec<Value>, String> {
    let root = document.root_element();
    let first = selector.matches(&root).then_some(root);
    let mut matches = Vec::new();
    let mut size = 0;
    for element in first.into_iter().chain(root.select(selector)) {
        if matches.len() == MAX_MATCHES {
            return Err("CSS selector matched more than 1,000 elements".into());
        }
        let value = match result_type {
            ResultType::Text => json!(element.text().collect::<String>().trim()),
            ResultType::Html => json!(element.html()),
            ResultType::Attribute => match element.attr(attribute) {
                Some(value) if source.is_some() && matches!(attribute, "href" | "src") => {
                    json!(resolve_link(value, source))
                }
                value => json!(value),
            },
        };
        size += parsers::serialized_size(&value)
            .map_err(|_| "could not encode CSS selector match")?
            + 1;
        if size > MAX_MATCH_BYTES {
            return Err("CSS selector matches exceed 2 MiB".into());
        }
        matches.push(value);
    }
    Ok(matches)
}

fn resolve_link(value: &str, source: Option<&Url>) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_LINK_BYTES {
        return None;
    }
    let url = match source {
        Some(source) => source.join(value),
        None => Url::parse(value),
    };
    match url {
        Ok(url)
            if matches!(url.scheme(), "https" | "http" | "mailto" | "tel")
                && url.username().is_empty()
                && url.password().is_none()
                && url.as_str().len() <= MAX_LINK_BYTES =>
        {
            Some(String::from(url))
        }
        Err(ParseError::RelativeUrlWithoutBase) if source.is_none() => Some(value.to_owned()),
        _ => None,
    }
}

fn markdown(mut document: Html, source: Option<&Url>) -> Result<String, String> {
    let mut attribute_bytes = 0;
    for node in document.tree.values_mut() {
        if let scraper::Node::Element(element) = node {
            element.attrs.retain_mut(|(name, value)| {
                let local = name.local.as_str();
                if local.starts_with("on") || matches!(local, "srcset" | "srcdoc" | "style") {
                    return false;
                }
                if matches!(local, "href" | "src") {
                    let Some(url) = resolve_link(value, source) else {
                        return false;
                    };
                    attribute_bytes += url.len();
                    *value = url.as_str().into();
                }
                true
            });
        }
        if attribute_bytes > MAX_MATCH_BYTES {
            return Err("resolved HTML links exceed 2 MiB".into());
        }
    }
    let html = document.html();
    let converter = htmd::HtmlToMarkdown::builder()
        .skip_tags(vec![
            "script", "style", "iframe", "object", "embed", "base", "template",
        ])
        .build();
    let result = converter
        .convert(html.as_str())
        .map_err(|error| error.to_string())?;
    if result.len() > MAX_MATCH_BYTES {
        return Err("converted Markdown exceeds 2 MiB".into());
    }
    Ok(result)
}
