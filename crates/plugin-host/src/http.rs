use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, ensure};
use reqwest::{Client, Method, Url, header};
use rustmation_credentials::Resolved;
use rustmation_nodes::{HttpOptions, apply_http_credential};

use super::host::{HttpRequest, HttpResponse};

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct Network {
    options: HttpOptions,
    client: Client,
}

impl Network {
    pub fn new(options: HttpOptions) -> Self {
        let client = options.authenticated_client();
        Self { options, client }
    }

    pub async fn fetch(
        &self,
        hosts: &HashSet<String>,
        request: HttpRequest,
        credential: Option<&Resolved>,
    ) -> Result<HttpResponse, String> {
        let url = Url::parse(&request.url).map_err(|_| "invalid plugin HTTP URL")?;
        let host = url.host_str().ok_or("plugin HTTP URL needs a host")?;
        if !(hosts.contains(host) || hosts.contains("*"))
            || !self.options.allows(&url)
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("plugin HTTP target is not allowed".into());
        }
        if request.headers.len() > 64
            || request
                .body
                .as_ref()
                .is_some_and(|body| body.len() > MAX_BODY_BYTES)
        {
            return Err("plugin HTTP request exceeds its size limit".into());
        }
        let method = Method::from_bytes(request.method.as_bytes())
            .map_err(|_| "invalid plugin HTTP method")?;
        if method == Method::CONNECT || method == Method::TRACE {
            return Err("plugin HTTP method is not allowed".into());
        }
        let mut builder = self.client.request(method, url);
        for (key, value) in request.headers {
            let name = header::HeaderName::from_bytes(key.as_bytes())
                .map_err(|_| "invalid plugin HTTP header")?;
            if matches!(
                name.as_str(),
                "host"
                    | "proxy-authorization"
                    | "connection"
                    | "upgrade"
                    | "content-length"
                    | "transfer-encoding"
            ) {
                return Err("plugin HTTP header is not allowed".into());
            }
            builder = builder.header(name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let mut request = builder.build().map_err(|_| "invalid plugin HTTP request")?;
        let encoded = credential
            .map(|credential| apply_http_credential(&mut request, credential))
            .transpose()?;
        let mut response = self
            .client
            .execute(request)
            .await
            .map_err(|_| "plugin HTTP request failed")?;
        let status = response.status().as_u16();
        let mut headers: Vec<_> = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
            })
            .collect();
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "could not read plugin HTTP response")?
        {
            if body.len() + chunk.len() > MAX_BODY_BYTES {
                return Err("plugin HTTP response exceeds 2 MiB".into());
            }
            body.extend_from_slice(&chunk);
        }
        if let (Some(credential), Some(encoded)) = (credential, encoded.as_ref()) {
            let redactor = credential.secrets.redactor(&[encoded.as_str()]);
            let text = std::str::from_utf8(&body)
                .map_err(|_| "authenticated plugin responses must be UTF-8")?;
            body = redactor.redact(text).into_bytes();
            if body.len() > MAX_BODY_BYTES {
                return Err("redacted plugin HTTP response exceeds 2 MiB".into());
            }
            for (name, value) in &mut headers {
                *name = redactor.redact(name);
                *value = redactor.redact(value);
            }
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

pub fn parse_allowlist(value: &str) -> Result<BTreeMap<String, HashSet<String>>> {
    let mut config = BTreeMap::<String, HashSet<String>>::new();
    for entry in value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let (kind, host) = entry
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("expected kind=host in RUSTMATION_PLUGIN_HTTP_ALLOW"))?;
        let (kind, host) = (kind.trim(), host.trim().to_ascii_lowercase());
        ensure!(
            !kind.is_empty() && !host.is_empty() && !host.contains(['/', '@']),
            "invalid plugin HTTP allowlist entry"
        );
        config.entry(kind.to_owned()).or_default().insert(host);
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustmation_credentials::SecretFields;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn applies_credentials_only_at_their_origin_and_redacts_reflections() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                assert!(request.len() < 4096);
                request.push(client.read_u8().await.unwrap());
            }
            assert!(
                String::from_utf8(request)
                    .unwrap()
                    .contains("authorization: Bearer fixture-secret")
            );
            client.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nX-Reflected: fixture-secret\r\nConnection: close\r\n\r\nfixture-secret",
            ).await.unwrap();
        });
        let credential = Resolved {
            kind: "httpBearer".into(),
            public: BTreeMap::from([("origin".into(), origin.clone())]),
            secrets: SecretFields::from_strings(BTreeMap::from([(
                "token".into(),
                "fixture-secret".into(),
            )])),
        };
        let make = |url: String| HttpRequest {
            method: "GET".into(),
            url,
            headers: vec![],
            body: None,
        };
        let hosts = HashSet::from(["127.0.0.1".into()]);
        let network = Network::new(HttpOptions::default());
        let response = network
            .fetch(&hosts, make(format!("{origin}/")), Some(&credential))
            .await
            .unwrap();
        assert!(
            !String::from_utf8(response.body)
                .unwrap()
                .contains("fixture-secret")
        );
        assert!(
            response
                .headers
                .iter()
                .all(|(_, value)| !value.contains("fixture-secret"))
        );
        assert_eq!(
            network
                .fetch(
                    &hosts,
                    make("http://127.0.0.1:1/".into()),
                    Some(&credential)
                )
                .await
                .err()
                .unwrap(),
            "authenticated requests must use the credential's exact origin",
        );
        server.await.unwrap();
    }
}
