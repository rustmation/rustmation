//! Stdio bridge for the Rustmation Streamable HTTP endpoint.
use std::{env, time::Duration};

use anyhow::{Context, Result, bail};
use reqwest::{Client, Url, header};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const LIMIT: u64 = 2 * 1024 * 1024;
const PROTOCOL_VERSION: &str = "MCP-Protocol-Version";

#[tokio::main]
async fn main() -> Result<()> {
    let url = env::var("RUSTMATION_MCP_URL")
        .context("set RUSTMATION_MCP_URL to the Rustmation /mcp URL")?
        .parse::<Url>()
        .map_err(|_| anyhow::anyhow!("invalid RUSTMATION_MCP_URL"))?;
    let loopback = match url.host_str() {
        Some("localhost" | "[::1]") => true,
        Some(host) => host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback()),
        None => false,
    };
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        bail!("use an HTTPS MCP URL or loopback HTTP; omit URL credentials and fragments");
    }
    let token = env::var("RUSTMATION_API_TOKEN").context("set RUSTMATION_API_TOKEN")?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(40))
        .build()?;
    let mut input = BufReader::new(tokio::io::stdin());
    let mut output = tokio::io::stdout();
    let mut line = Vec::new();
    let mut version = None;
    loop {
        line.clear();
        if (&mut input)
            .take(LIMIT + 1)
            .read_until(b'\n', &mut line)
            .await?
            == 0
        {
            return Ok(());
        }
        if line.len() as u64 > LIMIT {
            bail!("MCP input exceeds 2 MiB");
        }
        let message = match serde_json::from_slice::<Value>(&line) {
            Ok(message) if message.get("method").is_some() => message,
            _ => {
                write(&mut output, &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"expected a JSON-RPC message"}})).await?;
                continue;
            }
        };
        let initialize = message["method"] == "initialize";
        let mut request = client
            .post(url.clone())
            .bearer_auth(&token)
            .header(header::ACCEPT, "application/json, text/event-stream")
            .json(&message);
        if let Some(version) = &version {
            request = request.header(PROTOCOL_VERSION, version);
        }
        let response = forward(request).await;
        if let Some(id) = message.get("id") {
            let response = match response {
                Ok(Some(response)) => response,
                Ok(None) => rpc_error(id, "server did not return a result"),
                Err(error) => rpc_error(id, &error.to_string()),
            };
            if initialize {
                version = response["result"]["protocolVersion"]
                    .as_str()
                    .map(str::to_owned);
            }
            write(&mut output, &response).await?;
        }
    }
}

async fn forward(request: reqwest::RequestBuilder) -> Result<Option<Value>> {
    let mut response = request
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("MCP HTTP request failed"))?;
    if !response.status().is_success() {
        bail!("MCP server returned HTTP {}", response.status().as_u16());
    }
    if response.status() == reqwest::StatusCode::ACCEPTED {
        return Ok(None);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("could not read MCP response"))?
    {
        if (body.len() + chunk.len()) as u64 > LIMIT {
            bail!("MCP response exceeds 2 MiB");
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map(Some)
        .context("expected a JSON MCP response")
}

fn rpc_error(id: &Value, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":message}})
}

async fn write(output: &mut tokio::io::Stdout, value: &Value) -> Result<()> {
    output.write_all(&serde_json::to_vec(value)?).await?;
    output.write_all(b"\n").await?;
    output.flush().await?;
    Ok(())
}
