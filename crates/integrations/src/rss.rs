use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use feed_rs::{model::Entry, parser::Builder};
use quick_xml::{Reader, events::Event as XmlEvent};
use reqwest::{StatusCode, Url, header::LOCATION};
use rustmation_expr::{Scope, render};
use rustmation_nodes::{
    HttpOptions, MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems,
    Registry,
};
use rustmation_triggers::event::parse_rss_url;
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
const MAX_FEED_ENTRIES: usize = 1_000;
const MAX_REDIRECTS: usize = 5;
const MAX_OUTPUT_ENTRIES: usize = 10_000;
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) enum ReadMode {
    Trigger,
    Action,
}

pub(super) struct RssClient {
    policy: HttpOptions,
    client: reqwest::Client,
    timeout: Duration,
}

impl RssClient {
    pub(super) fn new() -> Self {
        Self::with_policy(HttpOptions {
            deny_private_networks: true,
        })
    }

    pub(super) fn with_policy(policy: HttpOptions) -> Self {
        let client = policy.authenticated_client();
        Self {
            policy,
            client,
            timeout: super::TIMEOUT,
        }
    }

    pub(super) async fn read(&self, url: &str, mode: ReadMode) -> Result<Vec<Entry>, NodeError> {
        let url = parse_rss_url(url).map_err(|error| NodeError::Config(error.to_string()))?;
        let (url, bytes) = tokio::time::timeout(self.timeout, self.download(url, mode))
            .await
            .map_err(|_| NodeError::Execution("feed request timed out".into()))??;
        // The trigger keeps its original parser settings so derived IDs stay the same.
        let base = matches!(mode, ReadMode::Action).then_some(url);
        tokio::task::spawn_blocking(move || parse_feed(&bytes, base.as_ref()))
            .await
            .map_err(|_| NodeError::Execution("could not parse feed".into()))?
    }

    async fn download(&self, mut url: Url, mode: ReadMode) -> Result<(Url, Vec<u8>), NodeError> {
        let mut redirects = 0;
        let mut response = loop {
            if !self.policy.allows(&url) {
                return Err(NodeError::Execution(
                    "feed host is blocked by the HTTP network policy".into(),
                ));
            }
            let response = self
                .client
                .get(url)
                .send()
                .await
                .map_err(|_| NodeError::Execution("feed request failed".into()))?;
            let status = response.status();
            if status.is_success() {
                break response;
            }
            if !matches!(
                status,
                StatusCode::MOVED_PERMANENTLY
                    | StatusCode::FOUND
                    | StatusCode::SEE_OTHER
                    | StatusCode::TEMPORARY_REDIRECT
                    | StatusCode::PERMANENT_REDIRECT
            ) {
                return Err(NodeError::Execution(format!("feed returned HTTP {status}")));
            }
            if matches!(mode, ReadMode::Trigger) {
                return Err(NodeError::Execution("feed URL returned a redirect".into()));
            }
            if redirects == MAX_REDIRECTS {
                return Err(NodeError::Execution("feed exceeded five redirects".into()));
            }
            url = redirect_target(&response)?;
            redirects += 1;
        };

        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| NodeError::Execution("could not read feed response body".into()))?
        {
            if bytes.len() + chunk.len() > MAX_FEED_BYTES {
                return Err(NodeError::Execution("feed exceeds 2 MiB".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((response.url().clone(), bytes))
    }
}

fn redirect_target(response: &reqwest::Response) -> Result<Url, NodeError> {
    let target = response
        .headers()
        .get(LOCATION)
        .and_then(|location| location.to_str().ok())
        .filter(|location| !location.is_empty())
        .and_then(|location| response.url().join(location).ok())
        .and_then(|url| parse_rss_url(url.as_str()).ok());
    target.ok_or_else(|| NodeError::Execution("feed returned an invalid redirect URL".into()))
}

fn parse_feed(bytes: &[u8], base: Option<&Url>) -> Result<Vec<Entry>, NodeError> {
    let invalid = || NodeError::Execution("invalid RSS, Atom or JSON feed".into());
    let bytes = if base.is_some() {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        // feed-rs can finish as soon as the RSS channel closes, before the document ends.
        match bytes.trim_ascii_start().first() {
            Some(b'<') if complete_xml_document(bytes) => bytes,
            Some(b'{') => bytes,
            _ => return Err(invalid()),
        }
    } else {
        bytes
    };
    let feed = Builder::new()
        .base_uri(base.map(Url::as_str))
        .build()
        .parse(bytes)
        .map_err(|_| invalid())?;
    if feed.entries.len() > MAX_FEED_ENTRIES {
        return Err(NodeError::Execution(
            "feed contains more than 1000 entries".into(),
        ));
    }
    Ok(feed.entries)
}

fn complete_xml_document(bytes: &[u8]) -> bool {
    let mut reader = Reader::from_reader(bytes);
    let mut depth = 0;
    let mut has_root = false;
    while let Ok(event) = reader.read_event() {
        match event {
            XmlEvent::Start(_) | XmlEvent::Empty(_) if depth == 0 && has_root => return false,
            XmlEvent::Start(_) => {
                has_root = true;
                depth += 1;
            }
            XmlEvent::Empty(_) => has_root = true,
            XmlEvent::End(_) => depth -= 1,
            XmlEvent::Eof => return has_root && depth == 0,
            XmlEvent::Decl(_) | XmlEvent::DocType(_) if has_root => return false,
            XmlEvent::Text(text) if depth == 0 && !text.iter().all(u8::is_ascii_whitespace) => {
                return false;
            }
            XmlEvent::CData(_) | XmlEvent::GeneralRef(_) if depth == 0 => return false,
            _ => {}
        }
    }
    false
}

struct RssRead(RssClient);

pub(super) fn register(registry: &mut Registry) {
    registry.register(Arc::new(RssRead(RssClient::new())));
}

fn feed_url(template: &str, scope: &Scope<'_>) -> Result<String, NodeError> {
    match render(template, scope) {
        Ok(Value::String(url)) => Ok(url),
        Ok(_) => Err(NodeError::Config(
            "Feed URL expression must produce a string".into(),
        )),
        Err(_) => Err(NodeError::Config("could not evaluate Feed URL".into())),
    }
}

#[async_trait]
impl Node for RssRead {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind: "integration.rss".into(),
            display_name: "RSS Feed Read".into(),
            category: "Integrations".into(),
            description: "Read the current entries from an RSS, Atom or JSON feed.".into(),
            icon: "rss".into(),
            inputs: vec![MAIN.into()],
            outputs: vec![MAIN.into()],
            dynamic_outputs: false,
            trigger: false,
            config_schema: json!({"fields":[
                {"name":"url","label":"Feed URL","type":"string","expression":true,"required":true}
            ]}),
            credentials: &[],
        }
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let items = ctx.take_main();
        if items.is_empty() {
            return Ok(NodeResult::main(Vec::new()));
        }
        let template = ctx.config["url"]
            .as_str()
            .filter(|url| !url.trim().is_empty())
            .ok_or_else(|| NodeError::Config("enter a feed URL".into()))?;
        let scope = ctx.scope();
        let mut output = Vec::new();
        let mut output_bytes = 2; // JSON array brackets.
        let mut errors = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let entries = match feed_url(template, &scope.item(item, &items, index)) {
                Ok(url) => self.0.read(url.trim(), ReadMode::Action).await,
                Err(error) => Err(error),
            };
            let entries = match entries {
                Ok(entries) => entries,
                Err(error) => {
                    ctx.item_error(&mut errors, index, item, error)?;
                    continue;
                }
            };
            for entry in entries {
                let value = entry_data(entry);
                let bytes = serde_json::to_vec(&value)
                    .map_err(|_| NodeError::Execution("could not encode feed entry".into()))?
                    .len();
                output_bytes += bytes + usize::from(!output.is_empty());
                if output.len() == MAX_OUTPUT_ENTRIES || output_bytes > MAX_OUTPUT_BYTES {
                    return Err(NodeError::Execution(
                        "feed output exceeds 10,000 entries or 8 MiB".into(),
                    ));
                }
                output.push(value);
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), output)]),
            errors,
        ))
    }
}

fn entry_data(entry: Entry) -> Value {
    let (content, content_type, content_url) = entry
        .content
        .map(|content| {
            // For inline RSS content, feed-rs sets src to the XML base URI.
            let external_url = if content.body.is_none() {
                content.src.map(|link| link.href)
            } else {
                None
            };
            (
                content.body,
                Some(content.content_type.to_string()),
                external_url,
            )
        })
        .unwrap_or_default();
    let media_urls = entry
        .media
        .into_iter()
        .flat_map(|group| group.content)
        .filter_map(|media| media.url.map(String::from));
    let links: Vec<_> = entry
        .links
        .into_iter()
        .map(|link| link.href)
        .chain(media_urls)
        .collect();
    json!({
        "id": entry.id,
        "title": entry.title.map(|title| title.content),
        "summary": entry.summary.map(|summary| summary.content),
        "content": content,
        "contentType": content_type,
        "contentUrl": content_url,
        "published": entry.published,
        "updated": entry.updated,
        "links": links,
        "authors": entry.authors.into_iter().map(|author| author.name).collect::<Vec<_>>(),
        "categories": entry.categories.into_iter().map(|category| category.term).collect::<Vec<_>>(),
    })
}
