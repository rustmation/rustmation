use std::collections::HashSet;
use std::io::{self, Write};
use std::time::Duration;

use reqwest::{Method, Request, Url, header};
use rustmation_credentials::Resolved;
use rustmation_expr::Scope;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{BodyType, Config as RequestConfig, HttpRequest, MAX_RESPONSE_BYTES, http_auth};
use crate::{NodeError, util::schema};

#[cfg(test)]
mod tests;

const DEFAULT_PAGES: usize = 10;
const MAX_PAGES: usize = 100;
const DEFAULT_ITEMS: usize = 10_000;
const MAX_ITEMS: usize = 100_000;
const MAX_URL_BYTES: usize = 8192;

#[derive(Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Config {
    pub(super) paginate: bool,
    pagination_next: String,
    pagination_items: String,
    pagination_max_pages: usize,
    pagination_max_items: usize,
    pagination_max_bytes: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            paginate: false,
            pagination_next: "/next".into(),
            pagination_items: "/results".into(),
            pagination_max_pages: DEFAULT_PAGES,
            pagination_max_items: DEFAULT_ITEMS,
            pagination_max_bytes: MAX_RESPONSE_BYTES,
        }
    }
}

impl Config {
    pub(super) fn validate(&self, request: &RequestConfig) -> Result<(), NodeError> {
        if !self.paginate {
            return Ok(());
        }
        let method = request.method.as_deref().unwrap_or("GET");
        if !method.eq_ignore_ascii_case("GET") || !matches!(request.body_type, BodyType::None) {
            return Err(NodeError::Config(
                "HTTP pagination requires GET without a request body".into(),
            ));
        }
        if !valid_pointer(&self.pagination_next)
            || !(self.pagination_items.is_empty() || valid_pointer(&self.pagination_items))
        {
            return Err(NodeError::Config(
                "use JSON pointers such as /next and /results for pagination".into(),
            ));
        }
        if !(1..=MAX_PAGES).contains(&self.pagination_max_pages)
            || !(1..=MAX_ITEMS).contains(&self.pagination_max_items)
            || !(1..=MAX_RESPONSE_BYTES).contains(&self.pagination_max_bytes)
        {
            return Err(NodeError::Config(format!(
                "HTTP pagination limits must be 1–{MAX_PAGES} pages, 1–{MAX_ITEMS} items, and 1–{MAX_RESPONSE_BYTES} bytes"
            )));
        }
        Ok(())
    }
}

fn valid_pointer(pointer: &str) -> bool {
    pointer.starts_with('/')
        && pointer
            .match_indices('~')
            .all(|(index, _)| matches!(pointer.as_bytes().get(index + 1), Some(b'0' | b'1')))
}

pub(super) fn fields() -> Vec<Value> {
    let field = |name, label, ty, default| {
        schema::show_if(
            schema::with(schema::field(name, label, ty), "default", default),
            "paginate",
            &["true"],
        )
    };
    vec![
        schema::with(
            schema::field("paginate", "Follow next page links", "boolean"),
            "default",
            json!(false),
        ),
        field(
            "paginationNext",
            "Next link (JSON pointer)",
            "string",
            json!("/next"),
        ),
        field(
            "paginationItems",
            "Items (JSON pointer)",
            "string",
            json!("/results"),
        ),
        field(
            "paginationMaxPages",
            "Maximum pages",
            "number",
            json!(DEFAULT_PAGES),
        ),
        field(
            "paginationMaxItems",
            "Maximum items",
            "number",
            json!(DEFAULT_ITEMS),
        ),
        field(
            "paginationMaxBytes",
            "Maximum response bytes",
            "number",
            json!(MAX_RESPONSE_BYTES),
        ),
    ]
}

pub(super) struct Budget {
    pages_left: usize,
    items_left: usize,
    bytes_left: usize,
    output: OutputBudget,
}

impl Budget {
    pub(super) fn new(config: &Config) -> Self {
        Self {
            pages_left: config.pagination_max_pages,
            items_left: config.pagination_max_items,
            bytes_left: config.pagination_max_bytes,
            output: OutputBudget(MAX_RESPONSE_BYTES),
        }
    }

    fn take_page(&mut self) -> Result<(), String> {
        if self.bytes_left == 0 {
            return Err("HTTP pagination exceeded the response byte budget".into());
        }
        self.pages_left = self
            .pages_left
            .checked_sub(1)
            .ok_or("HTTP pagination exceeded the page budget")?;
        Ok(())
    }

    fn take_items(&mut self, items: usize) -> Result<(), String> {
        self.items_left = self
            .items_left
            .checked_sub(items)
            .ok_or("HTTP pagination exceeded the item budget")?;
        Ok(())
    }
}

/// Count serialized output without making a second copy, including overhead
/// from redaction, JSON escaping, and the per-input response envelope.
struct OutputBudget(usize);

impl Write for OutputBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.checked_sub(bytes.len()).ok_or_else(|| {
            io::Error::other("HTTP pagination exceeded the serialized output byte limit")
        })?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl HttpRequest {
    pub(super) async fn paginate(
        &self,
        cfg: &RequestConfig,
        timeout: Duration,
        scope: &Scope<'_>,
        credential: Option<&Resolved>,
        budget: &mut Budget,
    ) -> Result<Value, String> {
        let mut request = self.build_request(cfg, Method::GET, timeout, scope, true)?;
        let origin = request.url().origin();
        if request.headers().contains_key(header::HOST)
            || request.headers().contains_key(header::PROXY_AUTHORIZATION)
        {
            return Err(
                "HTTP pagination does not allow Host or Proxy-Authorization overrides".into(),
            );
        }
        let headers = request.headers().clone();
        let mut visited = HashSet::new();
        let mut items = Vec::new();
        let mut first = None;
        loop {
            request.url_mut().set_fragment(None);
            let current = request.url();
            if !self.options.allows(current)
                || !current.username().is_empty()
                || current.password().is_some()
                || current.origin() != origin
            {
                return Err("HTTP pagination requires an allowed URL on the original origin without user information".into());
            }
            if current.as_str().len() > MAX_URL_BYTES {
                return Err("HTTP pagination URL exceeds 8,192 bytes".into());
            }
            if !visited.insert(current.clone()) {
                return Err("HTTP pagination repeated a page URL".into());
            }
            budget.take_page()?;
            let base = current.clone();
            let mut response = self
                .fetch(cfg, request, credential, &mut budget.bytes_left)
                .await?;
            let next = next_url(&base, &response.body, &cfg.pagination.pagination_next)?;
            let page_items = response
                .body
                .pointer_mut(&cfg.pagination.pagination_items)
                .and_then(Value::as_array_mut)
                .map(std::mem::take)
                .ok_or("HTTP pagination items pointer must select a JSON array")?;
            budget.take_items(page_items.len())?;
            let redactor = credential.map(|auth| {
                auth.secrets
                    .redactor(&[response.encoded.as_deref().map_or("", String::as_str)])
            });
            for mut item in page_items {
                if let Some(redactor) = &redactor {
                    item = http_auth::redact_json(redactor, item);
                }
                budget
                    .output
                    .write_all(b",")
                    .map_err(|error| error.to_string())?;
                serde_json::to_writer(&mut budget.output, &item)
                    .map_err(|error| error.to_string())?;
                items.push(item);
            }
            if first.is_none() {
                response.body = Value::Null;
                let metadata = response.output(credential);
                serde_json::to_writer(&mut budget.output, &metadata)
                    .map_err(|error| error.to_string())?;
                first = Some(metadata);
            }
            let Some(url) = next else {
                let mut output = first.expect("the first page was read");
                output["body"] = Value::Array(items);
                return Ok(output);
            };
            request = Request::new(Method::GET, url);
            *request.headers_mut() = headers.clone();
            *request.timeout_mut() = Some(timeout);
        }
    }
}

fn next_url(base: &Url, body: &Value, pointer: &str) -> Result<Option<Url>, String> {
    let link = match body.pointer(pointer) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(link)) => link.trim(),
        Some(_) => return Err("HTTP pagination next link must be a URL string or null".into()),
    };
    if link.is_empty() {
        return Ok(None);
    }
    if link.len() > MAX_URL_BYTES {
        return Err("HTTP pagination URL exceeds 8,192 bytes".into());
    }
    base.join(link)
        .map(Some)
        .map_err(|_| "HTTP pagination returned an invalid next URL".into())
}
