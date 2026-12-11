//! Executes a saved run snapshot one node at a time. Only the current node's
//! data is loaded; completed nodes are tracked with status and port counts.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::anyhow;
use chrono::{DateTime, Utc};
use rustmation_credentials::CredentialResolver;
use rustmation_db::{PgPool, RunStatus, Uuid, queue, subflows};
use rustmation_engine::{ERROR_PORT, Edge, Node, NodeCatalog, OnError};
use rustmation_nodes::{
    ItemError, MAIN, NodeContext, NodeError, NodeResult, PortItems, Registry, RunInfo,
};
use rustmation_observability::metrics;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, Span, field};

const HEARTBEAT_EVERY: Duration = Duration::from_secs(10);
const CANCEL_CHECK: Duration = Duration::from_millis(500);
const INLINE_RETRY: Duration = Duration::from_secs(5);
const RUN_TIMEOUT: &str = "run exceeded its timeout";

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Upper bound for the serialized output of one node.
    pub max_node_output_bytes: usize,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Succeeded,
    Failed(String),
    Cancelled,
    Suspended,
}

type PortCounts = HashMap<String, i64>;

enum Step {
    Completed(PortCounts),
    Halt(Outcome),
}

struct Execution<'a> {
    pool: &'a PgPool,
    registry: &'a Registry,
    limits: Limits,
    claim: queue::Claim,
    tenant: Uuid,
    flow: Uuid,
    manual: bool,
    deadline: Option<DateTime<Utc>>,
    info: RunInfo<'a>,
    credentials: &'a dyn CredentialResolver,
}

pub async fn run(
    pool: &PgPool,
    registry: &Registry,
    limits: Limits,
    run: queue::ClaimedRun,
    credentials: &dyn CredentialResolver,
) -> anyhow::Result<Outcome> {
    let claim = run.claim();
    let heartbeat = {
        let pool = pool.clone();
        tokio::spawn(async move {
            // Claiming the run already wrote the initial heartbeat.
            let mut tick = tokio::time::interval_at(
                tokio::time::Instant::now() + HEARTBEAT_EVERY,
                HEARTBEAT_EVERY,
            );
            loop {
                tick.tick().await;
                if let Err(err) = queue::heartbeat(&pool, claim).await {
                    tracing::warn!(run_id = %claim.id, %err, "heartbeat failed");
                }
            }
        })
    };
    let run_id = run.id.to_string();
    let execution = Execution {
        pool,
        registry,
        limits,
        claim,
        tenant: run.tenant_id,
        flow: run.flow_id,
        manual: run.mode == "manual",
        deadline: run
            .settings
            .0
            .timeout_ms
            .map(|ms| run.started_at + chrono::Duration::milliseconds(i64::from(ms))),
        info: RunInfo {
            tenant_id: Some(run.tenant_id),
            run_id: &run_id,
            input: &run.input.0,
            variables: &run.variables.0,
        },
        credentials,
    };
    let result = execution.walk(&run).await;
    heartbeat.abort();
    result
}

impl Execution<'_> {
    async fn walk(&self, run: &queue::ClaimedRun) -> anyhow::Result<Outcome> {
        let definition = &run.definition.0;
        let order = match definition.validate(self.registry) {
            Ok(order) => order,
            Err(error) => return Ok(Outcome::Failed(format!("invalid flow: {error}"))),
        };
        let trigger = match definition.select_trigger(self.registry, run.trigger_node.as_deref()) {
            Ok(node) => node,
            Err(error) => return Ok(Outcome::Failed(format!("invalid trigger: {error}"))),
        };
        let mut prior = if run.has_progress {
            queue::node_states(self.pool, self.tenant, run.id)
                .await?
                .into_iter()
                .map(|state| (state.node_id.clone(), state))
                .collect::<HashMap<_, _>>()
        } else {
            HashMap::new()
        };
        let mut incoming = HashMap::<&str, Vec<&Edge>>::new();
        for edge in &definition.edges {
            incoming.entry(&edge.to).or_default().push(edge);
        }
        let mut completed: HashMap<String, PortCounts> = HashMap::new();
        let only = run
            .stop_node
            .as_deref()
            .map(|target| definition.path_to(target));

        for node in order {
            if only
                .as_ref()
                .is_some_and(|path| !path.contains(node.id.as_str()))
            {
                continue;
            }
            let previous = match prior.remove(&node.id) {
                Some(state)
                    if matches!(state.status, RunStatus::Succeeded | RunStatus::Skipped) =>
                {
                    if !state.item_counts.0.is_empty() {
                        completed
                            .insert(node.id.clone(), state.item_counts.0.into_iter().collect());
                    }
                    continue;
                }
                Some(state) if state.status == RunStatus::Failed => {
                    return Ok(node_failed(
                        &node.id,
                        state.error.as_deref().unwrap_or("node failed"),
                    ));
                }
                state => state,
            };
            if queue::cancel_requested(self.pool, self.claim).await? {
                return Ok(Outcome::Cancelled);
            }
            if expired(self.deadline) {
                return Ok(Outcome::Failed(RUN_TIMEOUT.into()));
            }

            let inputs: Vec<_> = incoming
                .get(node.id.as_str())
                .into_iter()
                .flatten()
                .copied()
                .filter(|edge| {
                    completed
                        .get(&edge.from)
                        .and_then(|counts| counts.get(&edge.from_port))
                        .is_some_and(|count| *count > 0)
                })
                .collect();
            if node.id != trigger.id && inputs.is_empty() {
                queue::node_skipped(self.pool, self.claim, &node.id).await?;
                continue;
            }
            let span = tracing::info_span!(target: "rustmation", "node",
                node.id = %node.id, node.ty = %node.kind,
                input.items = field::Empty, output.items = field::Empty, output.bytes = field::Empty);
            match async {
                if node.disabled {
                    self.bypass_node(node, &inputs).await
                } else {
                    self.execute_node(node, &inputs, previous.as_ref()).await
                }
            }
            .instrument(span)
            .await?
            {
                Step::Completed(counts) => {
                    completed.insert(node.id.clone(), counts);
                }
                Step::Halt(outcome) => return Ok(outcome),
            }
        }
        Ok(Outcome::Succeeded)
    }

    async fn bypass_node(&self, node: &Node, edges: &[&Edge]) -> anyhow::Result<Step> {
        let output_port = self
            .registry
            .bypass_output(node)
            .ok_or_else(|| anyhow!("disabled node `{}` has no pass-through output", node.id))?;
        let mut inputs = self.load_inputs(edges).await?;
        let mut ordered_inputs = self
            .registry
            .input_ports(node)
            .into_iter()
            .filter_map(|port| inputs.remove(&port));
        let mut items = ordered_inputs.next().unwrap_or_default();
        items.extend(ordered_inputs.flatten());
        Span::current().record("input.items", items.len());
        self.store_output(
            node,
            PortItems::from([(output_port, items)]),
            queue::NodeCompletion::default(),
        )
        .await
    }

    async fn execute_node(
        &self,
        node: &Node,
        edges: &[&Edge],
        previous: Option<&queue::NodeState>,
    ) -> anyhow::Result<Step> {
        let _timer = metrics::node_timer(&node.kind);
        let implementation = self
            .registry
            .get(&node.kind)
            .ok_or_else(|| anyhow!("unknown node type `{}`", node.kind))?;
        let pinned = self.manual && !node.pin_data.is_empty();
        let references = if pinned {
            Default::default()
        } else {
            rustmation_expr::referenced_nodes(&node.config)
        };
        let referenced_outputs = if references.is_empty() {
            None
        } else {
            Some(
                rustmation_db::runs::expression_outputs(
                    self.pool,
                    self.tenant,
                    self.claim.id,
                    references,
                )
                .await?,
            )
        };
        let mut resumed = previous
            .is_some_and(|state| state.status == RunStatus::Waiting && state.retry_at.is_none());
        let mut retry_at = previous.and_then(|state| state.retry_at);
        if previous.is_some_and(|state| {
            node.kind != rustmation_triggers::subflow::EXECUTE_KIND
                && node.kind != "ai.agent"
                && state.status == RunStatus::Running
                && node
                    .settings
                    .retry
                    .is_some_and(|retry| state.attempts >= i32::from(retry.max_attempts))
        }) {
            return self
                .fail(node, "worker lost during the last node attempt")
                .await;
        }

        loop {
            if let Some(until) = retry_at.take() {
                tokio::select! {
                    biased;
                    result = self.wait_for_cancel() => {
                        result?;
                        return Ok(Step::Halt(Outcome::Cancelled));
                    }
                    _ = wait_until(Some(until)) => {}
                }
                if queue::cancel_requested(self.pool, self.claim).await? {
                    return Ok(Step::Halt(Outcome::Cancelled));
                }
            }
            if expired(self.deadline) {
                return self.fail(node, RUN_TIMEOUT).await;
            }

            let inputs = if pinned {
                PortItems::new()
            } else {
                self.load_inputs(edges)
                    .instrument(tracing::info_span!(target: "rustmation", "load_inputs"))
                    .await?
            };
            Span::current().record("input.items", inputs.values().map(Vec::len).sum::<usize>());
            let attempt = queue::node_started(self.pool, self.claim, &node.id).await?;
            let cancellation = CancellationToken::new();
            let node_deadline = node
                .settings
                .timeout_ms
                .map(|ms| Utc::now() + chrono::Duration::milliseconds(ms as i64));
            let deadline = self.earlier_deadline(node_deadline);
            let host = crate::ai::Host {
                pool: self.pool,
                scope: rustmation_db::ai::Agent {
                    tenant: self.tenant,
                    flow: self.flow,
                    claim: self.claim,
                    node: &node.id,
                    attempt,
                },
                deadline,
                byte_limit: self.limits.max_node_output_bytes,
            };
            let context = NodeContext {
                node_id: &node.id,
                config: &node.config,
                inputs,
                run: self.info,
                resumed,
                credentials: self.credentials,
                collect_item_errors: node.settings.on_error != OnError::Stop,
                cancellation: cancellation.clone(),
                node_outputs: referenced_outputs.as_ref(),
                ai: Some(&host),
            };
            let timeout = || NodeError::Execution("node exceeded its timeout".into());
            let budget_ok = pinned
                || !matches!(
                    node.kind.as_str(),
                    "ai.chat" | "ai.extract" | "ai.classify" | "ai.embed"
                )
                || rustmation_db::ai::within_budget(self.pool, self.tenant).await?;
            let result = tokio::select! {
                biased;
                result = self.wait_for_cancel() => {
                    cancellation.cancel();
                    result?;
                    return Ok(Step::Halt(Outcome::Cancelled));
                }
                _ = wait_until(deadline) => {
                    cancellation.cancel();
                    Err(timeout())
                }
                result = async {
                    if pinned {
                        return Ok(NodeResult::Output(node.pin_data.clone()));
                    }
                    if !budget_ok {
                        return Err(NodeError::Execution("tenant reached its monthly AI token budget".into()));
                    }
                    implementation.execute(context).await
                }.instrument(tracing::info_span!(target: "rustmation", "execute")) => result,
            };
            if matches!(result, Ok(NodeResult::Parked)) {
                return Ok(Step::Halt(Outcome::Suspended));
            }
            if expired(self.deadline) {
                return self.fail(node, RUN_TIMEOUT).await;
            }
            let result = if expired(node_deadline) {
                Err(timeout())
            } else {
                result
            };
            let (mut output, response, mut errors, failure) = match result {
                Ok(NodeResult::Output(output)) => (output, None, Vec::new(), None),
                Ok(NodeResult::OutputWithErrors { output, errors }) => (output, None, errors, None),
                Ok(NodeResult::Parked) => unreachable!("host already parked the run"),
                Ok(NodeResult::Ai {
                    output,
                    errors,
                    usage,
                }) => {
                    if rustmation_db::ai::record_usage(
                        self.pool,
                        self.tenant,
                        self.claim,
                        &node.id,
                        &usage,
                    )
                    .await?
                    {
                        metrics::ai_usage(usage.input_tokens, usage.output_tokens);
                    }
                    (output, None, errors, None)
                }
                Ok(NodeResult::Respond { response, output }) => {
                    (output, Some(response), Vec::new(), None)
                }
                Ok(NodeResult::Suspend { until }) if !resumed => {
                    self.delay(node, until, None, true).await?;
                    return Ok(Step::Halt(Outcome::Suspended));
                }
                Ok(NodeResult::Suspend { .. }) => (
                    PortItems::new(),
                    None,
                    Vec::new(),
                    Some("node suspended again after resuming".to_owned()),
                ),
                Ok(NodeResult::CallFlow { flow, wait, inputs }) => {
                    let result = subflows::dispatch(
                        self.pool,
                        subflows::Call {
                            claim: self.claim,
                            tenant: self.tenant,
                            node: &node.id,
                            key: &node.id,
                            attempt,
                            flow,
                            wait,
                            inputs: &inputs,
                            deadline,
                            byte_limit: self.limits.max_node_output_bytes,
                        },
                    )
                    .await;
                    match result {
                        Ok(subflows::Dispatch::Waiting) => {
                            return Ok(Step::Halt(Outcome::Suspended));
                        }
                        Ok(subflows::Dispatch::Items(items)) => (
                            PortItems::from([(MAIN.into(), items)]),
                            None,
                            Vec::new(),
                            None,
                        ),
                        Ok(subflows::Dispatch::ChildIds(ids)) => (
                            PortItems::from([(
                                MAIN.into(),
                                ids.into_iter().map(|id| json!({"runId": id})).collect(),
                            )]),
                            None,
                            Vec::new(),
                            None,
                        ),
                        Err(subflows::Error::Database(error)) => return Err(error.into()),
                        Err(error) => (PortItems::new(), None, Vec::new(), Some(error.to_string())),
                    }
                }
                Err(error) => (PortItems::new(), None, Vec::new(), Some(error.to_string())),
            };
            let summary = failure
                .clone()
                .or_else(|| errors.first().map(|error| error.error.clone()));
            if let Some(error) = &summary {
                if let Some(delay) = node
                    .settings
                    .retry
                    .and_then(|retry| retry.delay_after(attempt))
                {
                    let until = Utc::now() + chrono::Duration::from_std(delay)?;
                    let release = delay > INLINE_RETRY;
                    retry_at = Some(self.delay(node, until, Some(error), release).await?);
                    if release {
                        return Ok(Step::Halt(Outcome::Suspended));
                    }
                    resumed = false;
                    continue;
                }
                if node.settings.on_error == OnError::Stop {
                    return self.fail(node, error).await;
                }
                if failure.is_some() {
                    errors = self
                        .load_inputs(edges)
                        .await?
                        .into_values()
                        .flatten()
                        .map(|item| ItemError {
                            item,
                            error: error.clone(),
                        })
                        .collect();
                }
            }
            let error_count = i32::try_from(errors.len())
                .unwrap_or(i32::MAX)
                .max(i32::from(summary.is_some()));
            match node.settings.on_error {
                OnError::Continue if !errors.is_empty() => output
                    .entry(MAIN.into())
                    .or_default()
                    .extend(errors.into_iter().map(|error| error.item)),
                OnError::ErrorOutput if error_count > 0 => {
                    if errors.is_empty() {
                        errors.push(ItemError {
                            item: Value::Null,
                            error: summary.clone().unwrap_or_default(),
                        });
                    }
                    output.entry(ERROR_PORT.into()).or_default().extend(
                        errors
                            .into_iter()
                            .map(|error| json!({"error": error.error, "item": error.item})),
                    );
                }
                _ => {}
            }
            return self
                .store_output(
                    node,
                    output,
                    queue::NodeCompletion {
                        response: response.as_ref(),
                        error: summary.as_deref(),
                        error_count,
                        ..Default::default()
                    },
                )
                .await;
        }
    }

    async fn store_output(
        &self,
        node: &Node,
        output: PortItems,
        completion: queue::NodeCompletion<'_>,
    ) -> anyhow::Result<Step> {
        if node.disabled {
            if queue::cancel_requested(self.pool, self.claim).await? {
                return Ok(Step::Halt(Outcome::Cancelled));
            }
            if expired(self.deadline) {
                return self.fail(node, RUN_TIMEOUT).await;
            }
        }
        let serialized = match serialize(output, self.limits) {
            Ok(serialized) => serialized,
            Err(error) => return self.fail(node, &error).await,
        };
        let outputs: Vec<_> = serialized
            .iter()
            .map(|(port, json, count)| queue::PortOutput {
                port,
                items_json: json,
                item_count: *count,
            })
            .collect();
        async {
            if node.disabled {
                queue::node_bypassed(self.pool, self.claim, &node.id, &outputs).await
            } else {
                queue::node_succeeded(
                    self.pool,
                    self.claim,
                    &node.id,
                    queue::NodeCompletion {
                        outputs: &outputs,
                        ..completion
                    },
                )
                .await
            }
        }
        .instrument(tracing::info_span!(target: "rustmation", "store_output"))
        .await?;
        if !node.disabled && node.kind == rustmation_triggers::subflow::EXECUTE_KIND {
            subflows::release(self.pool, self.tenant, self.claim.id, &node.id).await?;
        }
        let bytes = outputs
            .iter()
            .filter(|output| output.item_count > 0)
            .map(|output| output.items_json.len())
            .sum::<usize>();
        metrics::node_output(bytes);
        Span::current().record("output.bytes", bytes);
        Span::current().record(
            "output.items",
            outputs.iter().map(|output| output.item_count).sum::<i64>(),
        );
        let counts = serialized
            .into_iter()
            .map(|(port, _, count)| (port, count))
            .collect();
        Ok(Step::Completed(counts))
    }

    fn earlier_deadline(&self, other: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
        [self.deadline, other].into_iter().flatten().min()
    }

    async fn delay(
        &self,
        node: &Node,
        until: DateTime<Utc>,
        error: Option<&str>,
        release: bool,
    ) -> rustmation_db::Result<DateTime<Utc>> {
        let until = self.deadline.map_or(until, |deadline| deadline.min(until));
        queue::node_delayed(self.pool, self.claim, &node.id, until, error, release).await?;
        Ok(until)
    }

    async fn fail(&self, node: &Node, error: &str) -> anyhow::Result<Step> {
        queue::node_failed(self.pool, self.claim, &node.id, error).await?;
        Ok(Step::Halt(node_failed(&node.id, error)))
    }

    async fn load_inputs(&self, edges: &[&Edge]) -> rustmation_db::Result<PortItems> {
        queue::input_items(self.pool, self.tenant, self.claim.id, edges).await
    }

    async fn wait_for_cancel(&self) -> rustmation_db::Result<()> {
        loop {
            tokio::time::sleep(CANCEL_CHECK).await;
            if queue::cancel_requested(self.pool, self.claim).await? {
                return Ok(());
            }
        }
    }
}

fn node_failed(node: &str, error: &str) -> Outcome {
    Outcome::Failed(format!("node `{node}` failed: {error}"))
}

fn expired(deadline: Option<DateTime<Utc>>) -> bool {
    deadline.is_some_and(|deadline| deadline <= Utc::now())
}

async fn wait_until(deadline: Option<DateTime<Utc>>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep((deadline - Utc::now()).to_std().unwrap_or_default()).await;
    } else {
        std::future::pending::<()>().await;
    }
}

fn serialize(ports: PortItems, limits: Limits) -> Result<Vec<(String, String, i64)>, String> {
    let mut total = 0usize;
    let mut out = Vec::with_capacity(ports.len());
    for (port, items) in ports {
        let json = serde_json::to_string(&items).map_err(|error| error.to_string())?;
        total += json.len();
        if total > limits.max_node_output_bytes {
            return Err(format!(
                "output is larger than the limit of {} bytes (RUSTMATION_MAX_NODE_OUTPUT_BYTES)",
                limits.max_node_output_bytes
            ));
        }
        out.push((port, json, items.len() as i64));
    }
    Ok(out)
}

/// Seconds without heartbeat after which a running run counts as abandoned.
pub const STALE_AFTER_SECS: i64 = HEARTBEAT_EVERY.as_secs() as i64 * 6;

#[cfg(test)]
mod tests;
