//! HTTP Request: one request per item.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use rustmation_credentials::Resolved;
use rustmation_expr::{Scope, render_string};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{descriptor, http_auth};
use crate::util::{KeyValue, config, schema};
use crate::{
    CredentialField, MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems,
};

/// Responses above this size fail the item instead of exhausting memory.
const MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
/// How much of an error body is quoted in the error message.
const ERROR_BODY_PREVIEW: usize = 500;
const CREDENTIAL_FIELD: CredentialField = CredentialField {
    field: "credential",
    types: http_auth::HTTP_CREDENTIALS,
    required: false,
};

#[derive(Debug, Clone, Default)]
pub struct HttpOptions {
    /// Refuse to connect to loopback, private, link-local and similar
    /// addresses (SSRF protection).
    pub deny_private_networks: bool,
}

impl HttpOptions {
    fn client_builder(&self) -> reqwest::ClientBuilder {
        let builder = reqwest::Client::builder()
            .user_agent(concat!("rustmation/", env!("CARGO_PKG_VERSION")));
        if self.deny_private_networks {
            builder.dns_resolver(Arc::new(PublicOnlyResolver))
        } else {
            builder
        }
    }

    pub fn authenticated_client(&self) -> reqwest::Client {
        self.client_builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("static authenticated HTTP client config")
    }

    pub fn allows(&self, url: &reqwest::Url) -> bool {
        if !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let address = url
            .host_str()
            .and_then(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().ok());
        !self.deny_private_networks || address.is_none_or(is_public)
    }
}

pub struct HttpRequest {
    client: reqwest::Client,
    authenticated_client: reqwest::Client,
    deny_private_networks: bool,
}

impl HttpRequest {
    pub fn new(options: &HttpOptions) -> Self {
        Self {
            client: options
                .client_builder()
                .redirect(reqwest::redirect::Policy::limited(5))
                .build()
                .expect("static HTTP client config"),
            authenticated_client: options.authenticated_client(),
            deny_private_networks: options.deny_private_networks,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    #[serde(default)]
    auth_mode: AuthMode,
    #[serde(default)]
    credential: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    url: String,
    /// Optional segments appended after evaluating and escaping each separately.
    #[serde(default)]
    path_segments: Vec<String>,
    #[serde(default)]
    query: Vec<KeyValue>,
    #[serde(default)]
    headers: Vec<KeyValue>,
    #[serde(default)]
    body_type: BodyType,
    #[serde(default)]
    body: String,
    #[serde(default)]
    body_fields: Vec<KeyValue>,
    #[serde(default)]
    content_type: String,
    #[serde(default)]
    timeout_secs: Option<u64>,
    #[serde(default)]
    response_format: ResponseFormat,
    /// Fail on non-2xx responses (default) instead of returning them.
    #[serde(default)]
    fail_on_error: Option<bool>,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum AuthMode {
    #[default]
    None,
    Credential,
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum BodyType {
    #[default]
    None,
    Json,
    Form,
    Raw,
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ResponseFormat {
    #[default]
    Auto,
    Json,
    Text,
}

#[async_trait]
impl Node for HttpRequest {
    fn descriptor(&self) -> NodeDescriptor {
        let body = &["json", "raw"];
        let mut node = descriptor(
            "core.http",
            "HTTP Request",
            "Network",
            "Sends one HTTP request per item and outputs status, headers and body.",
            "globe",
            schema::form(vec![
                schema::select(
                    "method",
                    "Method",
                    &[
                        ("GET", "GET"),
                        ("POST", "POST"),
                        ("PUT", "PUT"),
                        ("PATCH", "PATCH"),
                        ("DELETE", "DELETE"),
                        ("HEAD", "HEAD"),
                    ],
                    "GET",
                ),
                schema::with(
                    schema::with(
                        schema::field("url", "URL", "string"),
                        "expression",
                        json!(true),
                    ),
                    "placeholder",
                    json!("https://api.example.com/items/{{ $json.id }}"),
                ),
                schema::select(
                    "authMode",
                    "Authentication",
                    &[("none", "None"), ("credential", "Credential")],
                    "none",
                ),
                schema::show_if(
                    schema::field("credential", "Credential", "credential"),
                    "authMode",
                    &["credential"],
                ),
                schema::field("query", "Query parameters", "keyValue"),
                schema::field("headers", "Headers", "keyValue"),
                schema::select(
                    "bodyType",
                    "Body",
                    &[
                        ("none", "None"),
                        ("json", "JSON"),
                        ("form", "Form (urlencoded)"),
                        ("raw", "Raw"),
                    ],
                    "none",
                ),
                schema::show_if(
                    schema::with(
                        schema::field("body", "Body content", "code"),
                        "expression",
                        json!(true),
                    ),
                    "bodyType",
                    body,
                ),
                schema::show_if(
                    schema::field("bodyFields", "Form fields", "keyValue"),
                    "bodyType",
                    &["form"],
                ),
                schema::show_if(
                    schema::with(
                        schema::field("contentType", "Content type", "string"),
                        "placeholder",
                        json!("text/plain"),
                    ),
                    "bodyType",
                    &["raw"],
                ),
                schema::select(
                    "responseFormat",
                    "Response format",
                    &[("auto", "Auto-detect"), ("json", "JSON"), ("text", "Text")],
                    "auto",
                ),
                schema::with(
                    schema::field("timeoutSecs", "Timeout (seconds)", "number"),
                    "default",
                    json!(30),
                ),
                schema::with(
                    schema::field("failOnError", "Fail on non-2xx status", "boolean"),
                    "default",
                    json!(true),
                ),
            ]),
        );
        node.credentials = &[CREDENTIAL_FIELD];
        node
    }

    fn credential_fields(&self, config: &Value) -> &'static [CredentialField] {
        if config.get("authMode").and_then(Value::as_str) == Some("credential") {
            &[CredentialField {
                required: true,
                ..CREDENTIAL_FIELD
            }]
        } else {
            &[]
        }
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        let method: reqwest::Method = cfg
            .method
            .as_deref()
            .unwrap_or("GET")
            .to_ascii_uppercase()
            .parse()
            .map_err(|_| NodeError::Config("invalid method".into()))?;
        if cfg.url.trim().is_empty() {
            return Err(NodeError::Config("url is required".into()));
        }
        let timeout = Duration::from_secs(cfg.timeout_secs.unwrap_or(30).clamp(1, 600));
        let credential = if cfg.auth_mode == AuthMode::Credential {
            let id = cfg
                .credential
                .parse()
                .map_err(|_| NodeError::Config("select a valid HTTP credential".into()))?;
            Some(
                ctx.credentials
                    .resolve(id)
                    .await
                    .map_err(|err| NodeError::Execution(err.to_string()))?,
            )
        } else {
            None
        };
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut out = Vec::with_capacity(items.len());
        let mut errors = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let s = scope.item(item, &items, i);
            match self
                .request(&cfg, method.clone(), timeout, &s, credential.as_ref())
                .await
            {
                Ok(result) => out.push(result),
                Err(error) => {
                    let error = match &credential {
                        Some(auth) => auth.secrets.redact(&error),
                        None => error,
                    };
                    ctx.item_error(&mut errors, i, item, error)?;
                }
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), out)]),
            errors,
        ))
    }
}

impl HttpRequest {
    async fn request(
        &self,
        cfg: &Config,
        method: reqwest::Method,
        timeout: Duration,
        scope: &Scope<'_>,
        credential: Option<&Resolved>,
    ) -> Result<Value, String> {
        let url = render_string(&cfg.url, scope).map_err(|e| e.to_string())?;
        let mut url =
            reqwest::Url::parse(url.trim()).map_err(|e| format!("invalid URL `{url}`: {e}"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!("unsupported URL scheme `{}`", url.scheme()));
        }
        if self.deny_private_networks
            && let Some(ip) = url
                .host_str()
                .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
            && !is_public(ip)
        {
            return Err(format!("requests to {ip} are blocked (private network)"));
        }
        if !cfg.path_segments.is_empty() {
            let mut path = url
                .path_segments_mut()
                .map_err(|_| "base URL cannot contain path segments")?;
            path.pop_if_empty();
            for segment in &cfg.path_segments {
                let segment = render_string(segment, scope).map_err(|error| error.to_string())?;
                if segment.is_empty() || matches!(segment.as_str(), "." | "..") {
                    return Err("API path segments cannot be empty or dot segments".into());
                }
                path.push(&segment);
            }
        }

        let pairs = |list: &[KeyValue]| -> Result<Vec<(String, String)>, String> {
            list.iter()
                .filter(|kv| !kv.name.trim().is_empty())
                .map(|kv| {
                    Ok((
                        render_string(&kv.name, scope).map_err(|e| e.to_string())?,
                        render_string(&kv.value, scope).map_err(|e| e.to_string())?,
                    ))
                })
                .collect()
        };

        let client = if credential.is_some() {
            &self.authenticated_client
        } else {
            &self.client
        };
        let mut req = client
            .request(method, url)
            .timeout(timeout)
            .query(&pairs(&cfg.query)?);
        for (name, value) in pairs(&cfg.headers)? {
            req = req.header(name, value);
        }
        req = match cfg.body_type {
            BodyType::None => req,
            BodyType::Json => {
                let text = render_string(&cfg.body, scope).map_err(|e| e.to_string())?;
                let body: Value = if text.trim().is_empty() {
                    Value::Null
                } else {
                    serde_json::from_str(&text)
                        .map_err(|e| format!("body is not valid JSON: {e}"))?
                };
                req.json(&body)
            }
            BodyType::Form => req.form(&pairs(&cfg.body_fields)?),
            BodyType::Raw => {
                let content_type = if cfg.content_type.trim().is_empty() {
                    "text/plain"
                } else {
                    cfg.content_type.trim()
                };
                req.header(reqwest::header::CONTENT_TYPE, content_type)
                    .body(render_string(&cfg.body, scope).map_err(|e| e.to_string())?)
            }
        };

        let mut request = req.build().map_err(describe)?;
        let encoded = credential
            .map(|auth| http_auth::apply(&mut request, auth))
            .transpose()?;
        let redactor = credential.map(|auth| {
            auth.secrets
                .redactor(&[encoded.as_deref().map_or("", String::as_str)])
        });
        let request_error = |error: reqwest::Error| {
            if let Some(redactor) = &redactor {
                redactor.redact(&describe(error.without_url()))
            } else {
                describe(error)
            }
        };
        let mut resp = client.execute(request).await.map_err(request_error)?;
        let status = resp.status();
        let mut headers = Map::new();
        for (name, value) in resp.headers() {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            headers
                .entry(name.as_str())
                .and_modify(|v| {
                    if let Value::String(s) = v {
                        s.push_str(", ");
                        s.push_str(&value);
                    }
                })
                .or_insert(Value::String(value));
        }
        let is_json_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.contains("json"));

        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(request_error)? {
            if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
                return Err(format!(
                    "response is larger than {} MiB",
                    MAX_RESPONSE_BYTES / 1024 / 1024
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        let text = || String::from_utf8_lossy(&bytes).into_owned();
        let body = match cfg.response_format {
            ResponseFormat::Text => Value::String(text()),
            ResponseFormat::Json if bytes.is_empty() => Value::Null,
            ResponseFormat::Json => serde_json::from_slice(&bytes)
                .map_err(|e| format!("response is not valid JSON: {e}"))?,
            ResponseFormat::Auto if is_json_type => {
                serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(text()))
            }
            ResponseFormat::Auto => Value::String(text()),
        };

        if cfg.fail_on_error.unwrap_or(true) && !status.is_success() {
            let message = text();
            let safe = redactor
                .as_ref()
                .map_or_else(|| message.clone(), |redactor| redactor.redact(&message));
            let preview: String = safe.chars().take(ERROR_BODY_PREVIEW).collect();
            return Err(format!("request failed with status {status}: {preview}"));
        }
        let output = json!({ "status": status.as_u16(), "headers": headers, "body": body });
        Ok(match redactor {
            Some(redactor) => http_auth::redact_json(&redactor, output),
            None => output,
        })
    }
}

/// Error text including the cause chain (reqwest's own message is terse).
fn describe(err: reqwest::Error) -> String {
    let mut msg = err.to_string();
    let mut source = std::error::Error::source(&err);
    while let Some(cause) = source {
        msg.push_str(": ");
        msg.push_str(&cause.to_string());
        source = cause.source();
    }
    msg
}

/// DNS resolver that drops non-public addresses. Applies to redirects too.
struct PublicOnlyResolver;

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| is_public(a.ip()))
                .collect();
            if addrs.is_empty() {
                return Err(format!("{host} resolves only to blocked (private) addresses").into());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT
                || (a == 198 && (b == 18 || b == 19))) // benchmarking
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00 // unique local
                || (first & 0xffc0) == 0xfe80) // link local
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::{get, post};

    use super::*;
    use crate::builtin::test_support::{ctx, port};

    #[test]
    fn disabled_request_can_omit_its_required_credential_but_retains_references() {
        let registry = crate::Registry::with_builtins(&crate::BuiltinOptions::default());
        let mut flow: rustmation_engine::FlowDefinition = serde_json::from_value(json!({
            "nodes": [{"id":"http","type":"core.http","config":{"authMode":"credential"}}],
        }))
        .unwrap();
        assert!(registry.credential_references(&flow).is_err());
        flow.nodes[0].disabled = true;
        assert!(registry.credential_references(&flow).unwrap().is_empty());

        flow.nodes[0].config["credential"] = json!("invalid");
        assert!(registry.credential_references(&flow).is_err());
        let id = uuid::Uuid::new_v4();
        flow.nodes[0].config["credential"] = json!(id);
        let references = registry.credential_references(&flow).unwrap();
        assert_eq!(references[0].id, id);
        assert_eq!(references[0].allowed_types, http_auth::HTTP_CREDENTIALS);
    }

    async fn server() -> String {
        let app = Router::new()
            .route(
                "/users/{id}",
                get(
                    |axum::extract::Path(id): axum::extract::Path<u32>| async move {
                        axum::Json(json!({ "id": id, "name": format!("user{id}") }))
                    },
                ),
            )
            .route("/echo", post(|body: String| async move { body }))
            .route(
                "/fail",
                get(|| async { (StatusCode::BAD_GATEWAY, "upstream down") }),
            )
            .route("/big", get(|| async { "x".repeat(MAX_RESPONSE_BYTES + 1) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn node() -> HttpRequest {
        HttpRequest::new(&HttpOptions::default())
    }

    #[tokio::test]
    async fn requests_per_item_with_templates() {
        let base = server().await;
        let config = json!({ "url": format!("{base}/users/{{{{ $json.id }}}}") });
        let out = node()
            .execute(ctx(&config, vec![json!({ "id": 1 }), json!({ "id": 2 })]))
            .await
            .unwrap();
        let items = port(out, "main");
        assert_eq!(items[1]["status"], 200);
        assert_eq!(items[1]["body"], json!({ "id": 2, "name": "user2" }));
    }

    #[tokio::test]
    async fn sends_json_body() {
        let base = server().await;
        let config = json!({
            "method": "POST", "url": format!("{base}/echo"),
            "bodyType": "json", "body": "{\"n\": {{ $json.n }}}", "responseFormat": "json"
        });
        let out = node()
            .execute(ctx(&config, vec![json!({ "n": 5 })]))
            .await
            .unwrap();
        assert_eq!(port(out, "main")[0]["body"], json!({ "n": 5 }));
    }

    #[tokio::test]
    async fn fails_on_error_status_and_size() {
        let base = server().await;
        let config = json!({ "url": format!("{base}/fail") });
        let err = node()
            .execute(ctx(&config, vec![json!({})]))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("502"), "{err}");

        let lenient = json!({ "url": format!("{base}/fail"), "failOnError": false });
        let out = node()
            .execute(ctx(&lenient, vec![json!({})]))
            .await
            .unwrap();
        assert_eq!(port(out, "main")[0]["status"], 502);

        let big = json!({ "url": format!("{base}/big") });
        let err = node()
            .execute(ctx(&big, vec![json!({})]))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("larger than"), "{err}");
    }

    #[tokio::test]
    async fn blocks_private_networks_when_configured() {
        let base = server().await;
        let guarded = HttpRequest::new(&HttpOptions {
            deny_private_networks: true,
        });
        let config = json!({ "url": format!("{base}/users/1") });
        let err = guarded
            .execute(ctx(&config, vec![json!({})]))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("blocked"), "{err}");
        let by_name = json!({ "url": base.replace("127.0.0.1", "localhost") + "/users/1" });
        let err = guarded
            .execute(ctx(&by_name, vec![json!({})]))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("blocked"), "{err}");
    }

    #[test]
    fn classifies_addresses() {
        for private in [
            "10.1.2.3",
            "127.0.0.1",
            "169.254.169.254",
            "192.168.1.1",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(!is_public(private.parse().unwrap()), "{private}");
        }
        for public in ["1.1.1.1", "2606:4700::1111"] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
    }
}
