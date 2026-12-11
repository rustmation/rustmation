//! Shell Execute: runs a command with `sh -c` on the worker host.
//!
//! Not sandboxed. Registered only when `BuiltinOptions::enable_shell` is set;
//! run workers in containers when enabling it.

use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use rustmation_expr::{Scope, render_string};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};

use super::descriptor;
use crate::util::{KeyValue, config, schema};
use crate::{MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems};

pub const SHELL_KIND: &str = "core.shell";
/// Captured bytes per stream; the rest is discarded.
const MAX_OUTPUT_BYTES: u64 = 1024 * 1024;

pub struct Shell;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    #[serde(default)]
    command: String,
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    env: Vec<KeyValue>,
    #[serde(default)]
    timeout_secs: Option<u64>,
    #[serde(default)]
    continue_on_non_zero: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    /// Run once; templates see the first item.
    #[default]
    Once,
    PerItem,
}

#[async_trait]
impl Node for Shell {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            SHELL_KIND,
            "Shell Execute",
            "Advanced",
            "Runs a shell command on the worker and outputs exit code, stdout and stderr. Not sandboxed.",
            "square-terminal",
            schema::form(vec![
                schema::with(
                    schema::with(
                        schema::field("command", "Command", "code"),
                        "expression",
                        json!(true),
                    ),
                    "placeholder",
                    json!("echo \"{{ $json.name }}\""),
                ),
                schema::select(
                    "mode",
                    "Execute",
                    &[("once", "Once for all items"), ("perItem", "Once per item")],
                    "once",
                ),
                schema::field("cwd", "Working directory", "string"),
                schema::field("env", "Environment variables", "keyValue"),
                schema::with(
                    schema::field("timeoutSecs", "Timeout (seconds)", "number"),
                    "default",
                    json!(60),
                ),
                schema::with(
                    schema::field(
                        "continueOnNonZero",
                        "Continue on non-zero exit code",
                        "boolean",
                    ),
                    "default",
                    json!(false),
                ),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        if cfg.command.trim().is_empty() {
            return Err(NodeError::Config("command is required".into()));
        }
        let timeout = Duration::from_secs(cfg.timeout_secs.unwrap_or(60).clamp(1, 3600));
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut out = Vec::new();
        let mut errors = Vec::new();
        if cfg.mode == Mode::Once {
            static EMPTY: Value = Value::Null;
            let first = items.first().unwrap_or(&EMPTY);
            out.push(run(&cfg, timeout, &scope.item(first, &items, 0)).await?);
        } else {
            for (i, item) in items.iter().enumerate() {
                match run(&cfg, timeout, &scope.item(item, &items, i)).await {
                    Ok(result) => out.push(result),
                    Err(error) => ctx.item_error(&mut errors, i, item, error)?,
                }
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), out)]),
            errors,
        ))
    }
}

async fn run(cfg: &Config, timeout: Duration, scope: &Scope<'_>) -> Result<Value, NodeError> {
    let fail = |e: rustmation_expr::ExprError| NodeError::Execution(e.to_string());
    let command = render_string(&cfg.command, scope).map_err(fail)?;
    let mut cmd = tokio::process::Command::new("sh");
    cmd.arg("-c")
        .arg(&command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !cfg.cwd.trim().is_empty() {
        cmd.current_dir(render_string(&cfg.cwd, scope).map_err(fail)?);
    }
    for kv in cfg.env.iter().filter(|kv| !kv.name.trim().is_empty()) {
        cmd.env(
            kv.name.trim(),
            render_string(&kv.value, scope).map_err(fail)?,
        );
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| NodeError::Execution(format!("cannot start shell: {e}")))?;
    let stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let outcome = tokio::time::timeout(timeout, async {
        tokio::join!(read_capped(stdout), read_capped(stderr), child.wait())
    })
    .await;
    let (stdout, stderr, status) = match outcome {
        Ok(result) => result,
        Err(_) => {
            let _ = child.kill().await;
            return Err(NodeError::Execution(format!(
                "command timed out after {}s",
                timeout.as_secs()
            )));
        }
    };
    let status = status.map_err(|e| NodeError::Execution(e.to_string()))?;
    let exit_code = status.code().unwrap_or(-1);
    if exit_code != 0 && !cfg.continue_on_non_zero {
        let tail: String = stderr
            .chars()
            .rev()
            .take(500)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(NodeError::Execution(format!(
            "command exited with code {exit_code}: {}",
            tail.trim()
        )));
    }
    Ok(json!({ "exitCode": exit_code, "stdout": stdout, "stderr": stderr }))
}

/// Reads up to `MAX_OUTPUT_BYTES` and discards the rest so the child never
/// blocks on a full pipe.
async fn read_capped(mut stream: impl AsyncRead + Unpin) -> String {
    let mut buf = Vec::new();
    let _ = (&mut stream)
        .take(MAX_OUTPUT_BYTES)
        .read_to_end(&mut buf)
        .await;
    let discarded = tokio::io::copy(&mut stream, &mut tokio::io::sink())
        .await
        .unwrap_or(0);
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if discarded > 0 {
        text.push_str(&format!("\n… [{discarded} bytes truncated]"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::test_support::{ctx, port};

    #[tokio::test]
    async fn runs_per_item() {
        let config =
            json!({ "command": "echo \"hi {{ $json.name }}\"; echo err >&2", "mode": "perItem" });
        let out = Shell
            .execute(ctx(
                &config,
                vec![json!({ "name": "a" }), json!({ "name": "b" })],
            ))
            .await
            .unwrap();
        let items = port(out, "main");
        assert_eq!(
            items[1],
            json!({ "exitCode": 0, "stdout": "hi b\n", "stderr": "err\n" })
        );
    }

    #[tokio::test]
    async fn non_zero_exit_and_timeout() {
        let failing = json!({ "command": "echo boom >&2; exit 3" });
        let err = Shell
            .execute(ctx(&failing, vec![json!({})]))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("code 3: boom"), "{err}");

        let tolerated = json!({ "command": "exit 3", "continueOnNonZero": true });
        let out = Shell
            .execute(ctx(&tolerated, vec![json!({})]))
            .await
            .unwrap();
        assert_eq!(port(out, "main")[0]["exitCode"], 3);

        let slow = json!({ "command": "sleep 5", "timeoutSecs": 1 });
        let err = Shell
            .execute(ctx(&slow, vec![json!({})]))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
    }

    #[tokio::test]
    async fn caps_output() {
        let config = json!({ "command": "head -c 1100000 /dev/zero | tr '\\0' a" });
        let out = Shell.execute(ctx(&config, vec![json!({})])).await.unwrap();
        let stdout = port(out, "main")[0]["stdout"].as_str().unwrap().to_owned();
        assert!(stdout.ends_with("bytes truncated]"));
    }

    #[test]
    fn disabled_by_default() {
        let registry = crate::Registry::with_builtins(&crate::BuiltinOptions::default());
        assert!(registry.get(SHELL_KIND).is_none());
        assert!(
            registry
                .unavailable(SHELL_KIND)
                .unwrap()
                .contains("RUSTMATION_ENABLE_SHELL_NODE")
        );
    }
}
