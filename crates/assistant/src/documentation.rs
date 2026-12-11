use std::time::Duration;

use rustmation_nodes::HttpOptions;
use url::Url;

use crate::Error;

const MAX_SOURCE_BYTES: usize = 32 * 1024;
const MAX_CONTEXT_CHARS: usize = 12 * 1024;

pub async fn fetch_documentation(location: &str) -> Result<String, Error> {
    let options = HttpOptions {
        deny_private_networks: true,
    };
    let url = Url::parse(location).map_err(|_| Error::DocumentationUrl)?;
    if !options.allows(&url)
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::DocumentationUrl);
    }

    let mut response = options
        .authenticated_client()
        .get(url)
        .timeout(Duration::from_secs(8))
        .header(
            "Accept",
            "text/plain, text/markdown, text/html, application/json",
        )
        .send()
        .await
        .map_err(|_| Error::Documentation)?;
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !response.status().is_success()
        || !(content_type.starts_with("text/") || content_type.starts_with("application/json"))
    {
        return Err(Error::Documentation);
    }
    let html = content_type.starts_with("text/html");
    let mut data = Vec::new();
    while let Some(bytes) = response.chunk().await.map_err(|_| Error::Documentation)? {
        let left = MAX_SOURCE_BYTES - data.len();
        data.extend_from_slice(&bytes[..bytes.len().min(left)]);
        if data.len() == MAX_SOURCE_BYTES {
            break;
        }
    }
    let text = String::from_utf8_lossy(&data);
    // The assistant receives plain text and never renders remote markup.
    let text = if html {
        html_text(&text)
    } else {
        text.into_owned()
    };
    let result: String = text.chars().take(MAX_CONTEXT_CHARS).collect();
    if result.trim().is_empty() {
        return Err(Error::Documentation);
    }
    Ok(result)
}

fn html_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut text = String::new();
    let mut offset = 0;
    while let Some(tag) = html[offset..].find('<') {
        let tag = offset + tag;
        text.push_str(&html[offset..tag]);
        let Some(end) = html[tag..].find('>') else {
            return text;
        };
        let end = tag + end + 1;
        let skip = ["script", "style", "head"].into_iter().find(|name| {
            lower[tag + 1..end]
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                == Some(*name)
        });
        offset = if let Some(name) = skip {
            let Some(close) = lower[end..].find(&format!("</{name}")) else {
                return text;
            };
            let close = end + close;
            let Some(end) = lower[close..].find('>') else {
                return text;
            };
            close + end + 1
        } else {
            end
        };
        text.push(' ');
    }
    text.push_str(&html[offset..]);
    text
}
