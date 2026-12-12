use std::collections::BTreeMap;

use chrono::{Duration, Utc};
use serde_json::{Value, json};
use tracing::Span;
use wormation_db::{RunStatus, queue, subflows};
use wormation_engine::{Edge, Node};
use wormation_nodes::{MAIN, PortItems};
use wormation_triggers::subflow::{BatchConfig, BatchFailure, MAX_BATCH_ITEMS, MAX_CALLS};

use super::{Execution, Outcome, RUN_TIMEOUT, Step, expired, trace};

impl Execution<'_> {
    pub(super) async fn execute_batches(
        &self,
        node: &Node,
        edges: &[&Edge],
        previous: Option<&queue::NodeState>,
        trace: &mut trace::Capture<'_>,
    ) -> anyhow::Result<Step> {
        let config = BatchConfig::parse(&node.config)?;
        let attempt = queue::node_started(self.pool, self.claim, &node.id).await?;
        trace.set_attempt(attempt);

        let start = previous
            .filter(|state| state.attempts == attempt)
            .map_or_else(Utc::now, |state| state.started_at);
        let node_limit = node
            .settings
            .timeout_ms
            .map_or(Duration::days(1), |ms| Duration::milliseconds(ms as i64));
        let deadline = self.earlier_deadline(Some(start + node_limit));
        let progress =
            subflows::batch_progress(self.pool, self.tenant, self.claim.id, &node.id, attempt)
                .await?;

        if expired(deadline) {
            if let Some(child) = progress
                .last_child
                .filter(|_| progress.last_status.is_none())
            {
                wormation_db::runs::request_cancel(self.pool, self.tenant, child).await?;
            }
            return Ok(Step::Failed(
                if expired(self.deadline) {
                    RUN_TIMEOUT
                } else {
                    "serial batches exceeded the node deadline"
                }
                .into(),
            ));
        }
        if let Some(child) = progress.last_child {
            let Some(status) = progress.last_status else {
                // A waiting parent is only claimable when its child finishes or
                // the deadline is reached. Never dispatch around a live child.
                anyhow::bail!("serial batch {child} is still running on a resumed claim");
            };
            if status != RunStatus::Succeeded && config.batch_failure == BatchFailure::Stop {
                return Ok(Step::Failed(format!(
                    "batch {} (run {child}) {}: {}",
                    progress.enqueued,
                    status.as_str(),
                    progress.last_error.as_deref().unwrap_or("no error details")
                )));
            }
        }

        let byte_limit = self.limits.max_node_output_bytes;
        if progress.output_bytes > byte_limit as i64 {
            return Ok(Step::Failed(subflows::Error::OutputSize.to_string()));
        }
        let offset = i64::from(progress.enqueued) * config.batch_size as i64;
        let read_start = trace.begin();
        let input = queue::input_batch(
            self.pool,
            self.tenant,
            self.claim.id,
            edges,
            queue::BatchWindow {
                offset,
                limit: config.batch_size as i64,
                byte_limit: byte_limit as i64,
            },
        )
        .await?;
        trace.end("read_inputs", read_start);
        if input.total as usize > MAX_BATCH_ITEMS
            || (input.total as usize).div_ceil(config.batch_size) > MAX_CALLS
        {
            return Ok(Step::Failed(format!(
                "serial batches are limited to {MAX_BATCH_ITEMS} items and {MAX_CALLS} child runs"
            )));
        }

        if offset < input.total {
            let Some(items) = input.items else {
                return Ok(Step::Failed(subflows::Error::InputSize.to_string()));
            };
            Span::current().record("input.items", items.len());
            if expired(deadline) {
                return Ok(Step::Failed("serial batches exceeded the deadline".into()));
            }
            trace.flush(self, &node.id).await;
            return match subflows::dispatch_batch(
                self.pool,
                subflows::Call {
                    claim: self.claim,
                    tenant: self.tenant,
                    node: &node.id,
                    key: &node.id,
                    attempt,
                    target: &wormation_triggers::subflow::Target::Flow(config.flow_id),
                    inputs: &[Value::Array(items)],
                    wait: true,
                    deadline,
                    byte_limit,
                },
                subflows::BatchPosition {
                    ordinal: progress.enqueued + 1,
                    flow_version: progress.flow_version,
                    collect_results: config.collect_results,
                },
            )
            .await
            {
                Ok(subflows::Dispatch::Waiting) => Ok(Step::Halt(Outcome::Suspended)),
                Ok(_) => anyhow::bail!("serial batch was already dispatched on this claim"),
                Err(subflows::Error::Database(error)) => Err(error.into()),
                Err(error) => Ok(Step::Failed(error.to_string())),
            };
        }

        let mut summary = json!({
            "items": input.total,
            "batches": progress.enqueued,
            "succeeded": progress.succeeded,
            "failed": progress.failed,
        });
        if config.collect_results {
            summary["results"] = Value::Array(
                subflows::batch_results(self.pool, self.tenant, self.claim.id, &node.id, attempt)
                    .await?,
            );
        }
        let error = (progress.failed > 0).then(|| format!("{} batches failed", progress.failed));
        self.store_output(
            node,
            PortItems::from([(MAIN.into(), vec![summary])]),
            BTreeMap::new(),
            queue::NodeCompletion {
                error: error.as_deref(),
                error_count: progress.failed,
                ..Default::default()
            },
            trace,
            None,
        )
        .await
    }
}
