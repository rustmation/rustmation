use std::pin::Pin;
use std::time::Duration;

use rustmation_app::runs as application;
use rustmation_db::{PgPool, Uuid, flows, queue, runs};
use tokio::sync::{broadcast, mpsc};
use tokio_stream::Stream;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use super::convert::{
    definition_from_pb, definition_to_pb, node_state_to_pb, run_to_pb, settings_from_pb,
    settings_to_pb,
};
use super::pb::{self, run_service_server::RunService};
use super::{app_err, db_err, parse_id};
use crate::{AppState, auth};

const DEFAULT_PAGE: i32 = 50;
const MAX_PAGE: i32 = 500;
/// WatchRun re-checks at least this often, in case a notification was lost.
const WATCH_FALLBACK: Duration = Duration::from_secs(2);

pub struct RunApi {
    state: AppState,
}

impl RunApi {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

/// Current run state (no item data), or `None` if the run is not visible.
async fn load_state(
    pool: &PgPool,
    tenant: Uuid,
    run_id: Uuid,
) -> Result<Option<pb::RunState>, Status> {
    let Some((run, nodes)) = application::state(pool, tenant, run_id)
        .await
        .map_err(app_err)?
    else {
        return Ok(None);
    };
    Ok(Some(run_state(run, nodes)))
}

fn run_state(run: runs::RunSummary, nodes: Vec<queue::NodeState>) -> pb::RunState {
    let mut usage = rustmation_ai::Usage::default();
    for node in &nodes {
        if let Some(value) = &node.usage
            && let Ok(value) = serde_json::from_value::<rustmation_ai::Usage>(value.0.clone())
        {
            usage.add(value);
        }
    }
    pb::RunState {
        run: Some(run_to_pb(run)),
        nodes: nodes.into_iter().map(node_state_to_pb).collect(),
        usage: (!usage.model.is_empty()).then_some(pb::AiUsage {
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cost_micros: usage.cost_micros,
        }),
    }
}

fn is_final(state: &pb::RunState) -> bool {
    state
        .run
        .as_ref()
        .is_some_and(|r| matches!(r.status.as_str(), "succeeded" | "failed" | "cancelled"))
}

type WatchStream = Pin<Box<dyn Stream<Item = Result<pb::WatchRunResponse, Status>> + Send>>;

#[tonic::async_trait]
impl RunService for RunApi {
    async fn list_agent_steps(
        &self,
        req: Request<pb::ListAgentStepsRequest>,
    ) -> Result<Response<pb::ListAgentStepsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req.into_inner();
        let run = parse_id(&input.run_id)?;
        let limit = if input.limit <= 0 {
            10
        } else {
            input.limit.min(20)
        };
        let (steps, total) = rustmation_db::ai::trace(
            &self.state.pool,
            tenant,
            run,
            &input.node_id,
            limit.into(),
            input.offset.max(0).into(),
        )
        .await
        .map_err(db_err)?;
        Ok(Response::new(pb::ListAgentStepsResponse {
            steps: steps
                .into_iter()
                .map(|row| pb::AgentStep {
                    attempt: row.attempt,
                    item_index: row.item_index,
                    ordinal: row.ordinal,
                    recorded_at: row.recorded_at.to_rfc3339(),
                    step_json: serde_json::to_string(&row.step.0).unwrap_or_default(),
                })
                .collect(),
            total,
        }))
    }

    async fn list_child_runs(
        &self,
        req: Request<pb::ListChildRunsRequest>,
    ) -> Result<Response<pb::ListChildRunsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req.into_inner();
        let parent = parse_id(&input.run_id)?;
        let limit = if input.limit <= 0 {
            20
        } else {
            input.limit.min(100)
        };
        let (children, total) = runs::children(
            &self.state.pool,
            tenant,
            parent,
            &input.node_id,
            limit.into(),
            input.offset.max(0).into(),
        )
        .await
        .map_err(db_err)?;
        Ok(Response::new(pb::ListChildRunsResponse {
            runs: children.into_iter().map(run_to_pb).collect(),
            total,
        }))
    }

    async fn start_run(
        &self,
        req: Request<pb::StartRunRequest>,
    ) -> Result<Response<pb::StartRunResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        if req.get_ref().draft.is_some() {
            auth::require_scope(&req, rustmation_auth::Scope::FlowsWrite)?;
        }
        if !req.get_ref().reuse_run_id.is_empty() {
            auth::require_scope(&req, rustmation_auth::Scope::RunsRead)?;
        }
        let req = req.into_inner();
        let flow_id = parse_id(&req.flow_id)?;
        let input = if req.input_json.trim().is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_str(&req.input_json)
                .map_err(|e| Status::invalid_argument(format!("invalid input JSON: {e}")))?
        };
        let definition = req.draft.as_ref().map(definition_from_pb).transpose()?;
        let kinds = definition.as_ref().map(|definition| {
            definition
                .nodes
                .iter()
                .map(|node| node.kind.as_str())
                .collect()
        });
        let registry = self.state.tenant_nodes(tenant, kinds.as_ref()).await?;
        let draft_settings = req
            .draft
            .as_ref()
            .and_then(|draft| draft.settings.as_ref())
            .map(settings_from_pb)
            .transpose()?;
        let run_id = application::start(
            &self.state.pool,
            &registry,
            tenant,
            application::Start {
                flow: flow_id,
                draft: definition.as_ref(),
                trigger_node: (!req.trigger_node_id.is_empty())
                    .then_some(req.trigger_node_id.as_str()),
                target_node: (!req.target_node_id.is_empty())
                    .then_some(req.target_node_id.as_str()),
                reuse_run: (!req.reuse_run_id.is_empty())
                    .then(|| parse_id(&req.reuse_run_id))
                    .transpose()?,
                settings: draft_settings.as_ref(),
                input: &input,
            },
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::StartRunResponse {
            run_id: run_id.to_string(),
        }))
    }

    async fn get_node_pin(
        &self,
        req: Request<pb::GetNodePinRequest>,
    ) -> Result<Response<pb::GetNodePinResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req.into_inner();
        let id = parse_id(&input.run_id)?;
        let port = if input.port.is_empty() {
            rustmation_engine::MAIN_PORT
        } else {
            &input.port
        };
        let Some((_, items)) = runs::pin_output(&self.state.pool, tenant, id, &input.node_id, port)
            .await
            .map_err(db_err)?
        else {
            return Err(Status::not_found("no retained items on this port"));
        };
        let items = items
            .ok_or_else(|| Status::resource_exhausted("pinning is limited to 1 MiB per node"))?;
        Ok(Response::new(pb::GetNodePinResponse {
            items_json: items.0.to_string(),
        }))
    }

    async fn retry_run(
        &self,
        req: Request<pb::RetryRunRequest>,
    ) -> Result<Response<pb::RetryRunResponse>, Status> {
        use queue::RetryResult;

        let tenant = auth::tenant(&req)?;
        let req = req.into_inner();
        let run = parse_id(&req.run_id)?;
        let resume = match pb::RetryFrom::try_from(req.from) {
            Ok(pb::RetryFrom::Unspecified | pb::RetryFrom::Start) => false,
            Ok(pb::RetryFrom::FailedNode) => true,
            Err(_) => return Err(Status::invalid_argument("invalid retry mode")),
        };
        let retry = queue::retry(
            &self.state.pool,
            tenant,
            run,
            resume,
            req.use_saved_definition,
        )
        .await
        .map_err(db_err)?;
        let id = match retry {
            RetryResult::Queued(id) => id,
            RetryResult::NotFound => return Err(Status::not_found("run not found")),
            RetryResult::NotFailed => {
                return Err(Status::failed_precondition(
                    "only failed runs can be retried",
                ));
            }
            RetryResult::MissingOutputs => {
                return Err(Status::failed_precondition(
                    "the run's outputs were discarded; retry from the start",
                ));
            }
            RetryResult::ChangedDefinition => {
                return Err(Status::failed_precondition(
                    "the saved graph changed; retry from the start or use the original graph",
                ));
            }
        };
        Ok(Response::new(pb::RetryRunResponse {
            run_id: id.to_string(),
        }))
    }

    async fn cancel_run(
        &self,
        req: Request<pb::CancelRunRequest>,
    ) -> Result<Response<pb::CancelRunResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let run_id = parse_id(&req.get_ref().run_id)?;
        let status = application::cancel(&self.state.pool, tenant, run_id)
            .await
            .map_err(app_err)?;
        Ok(Response::new(pb::CancelRunResponse {
            status: status.as_str().into(),
        }))
    }

    async fn delete_run(
        &self,
        req: Request<pb::DeleteRunRequest>,
    ) -> Result<Response<pb::DeleteRunResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let run = parse_id(&req.get_ref().run_id)?;
        let pool = &self.state.pool;
        if !runs::delete(pool, tenant, run).await.map_err(db_err)? {
            return Err(
                match runs::status(pool, tenant, run).await.map_err(db_err)? {
                    Some(_) => Status::failed_precondition("only completed runs can be deleted"),
                    None => Status::not_found("run not found"),
                },
            );
        }
        Ok(Response::new(pb::DeleteRunResponse {}))
    }

    async fn delete_runs(
        &self,
        req: Request<pb::DeleteRunsRequest>,
    ) -> Result<Response<pb::DeleteRunsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let req = req.into_inner();
        let flow = parse_id(&req.flow_id)?;
        let before = chrono::DateTime::parse_from_rfc3339(&req.before)
            .map_err(|_| Status::invalid_argument("before must be an RFC 3339 timestamp"))?
            .to_utc();
        let pool = &self.state.pool;
        if flows::get(pool, tenant, flow)
            .await
            .map_err(db_err)?
            .is_none()
        {
            return Err(Status::not_found("flow not found"));
        }
        let deleted = runs::delete_before(pool, tenant, flow, before)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::DeleteRunsResponse { deleted }))
    }

    async fn get_run(
        &self,
        req: Request<pb::GetRunRequest>,
    ) -> Result<Response<pb::GetRunResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let run_id = parse_id(&req.get_ref().run_id)?;
        let run = application::get(&self.state.pool, tenant, run_id)
            .await
            .map_err(app_err)?;
        let nodes = queue::node_states(&self.state.pool, tenant, run_id)
            .await
            .map_err(db_err)?;
        let flow_id = run.summary.flow_id.to_string();
        let (def_nodes, def_edges) = definition_to_pb(run.definition.0);
        Ok(Response::new(pb::GetRunResponse {
            state: Some(run_state(run.summary, nodes)),
            definition: Some(pb::Flow {
                id: flow_id,
                nodes: def_nodes,
                edges: def_edges,
                settings: Some(settings_to_pb(run.settings.0)),
                ..Default::default()
            }),
        }))
    }

    async fn list_runs(
        &self,
        req: Request<pb::ListRunsRequest>,
    ) -> Result<Response<pb::ListRunsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let req = req.get_ref();
        let flow_id = parse_id(&req.flow_id)?;
        let limit = if req.limit <= 0 {
            20
        } else {
            req.limit.min(100)
        };
        let (rows, total) = application::list(
            &self.state.pool,
            tenant,
            flow_id,
            limit.into(),
            req.offset.max(0).into(),
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::ListRunsResponse {
            runs: rows.into_iter().map(run_to_pb).collect(),
            total,
        }))
    }

    async fn list_executions(
        &self,
        req: Request<pb::ListExecutionsRequest>,
    ) -> Result<Response<pb::ListExecutionsResponse>, Status> {
        fn nonempty(value: &str) -> Option<&str> {
            (!value.is_empty()).then_some(value)
        }

        let tenant = auth::tenant(&req)?;
        let input = req.get_ref();
        let page = application::list_executions(
            &self.state.pool,
            tenant,
            application::ListExecutions {
                flow_id: nonempty(&input.flow_id),
                status: nonempty(&input.status),
                source: nonempty(&input.source),
                from: nonempty(&input.from),
                to: nonempty(&input.to),
                cursor: nonempty(&input.cursor),
                limit: input.limit,
            },
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::ListExecutionsResponse {
            from: page.from.to_rfc3339(),
            to: page.to.to_rfc3339(),
            executions: page
                .executions
                .into_iter()
                .map(|row| pb::Execution {
                    id: row.id.to_string(),
                    flow_id: row.flow_id.to_string(),
                    flow_name: row.flow_name,
                    status: row.status,
                    source: row.source,
                    created_at: row.created_at.to_rfc3339(),
                    elapsed_seconds: row.elapsed_seconds,
                    trigger_node_id: row.trigger_node_id.unwrap_or_default(),
                    trigger_node_name: row.trigger_node_name.unwrap_or_default(),
                    trigger_node_type: row.trigger_node_type.unwrap_or_default(),
                    retry: row.retry,
                })
                .collect(),
            summary: page.summary.map(|stats| pb::ExecutionSummary {
                total: stats.total,
                succeeded: stats.succeeded,
                failed: stats.failed,
                cancelled: stats.cancelled,
                queued: stats.queued,
                running: stats.running,
                waiting: stats.waiting,
                average_elapsed_seconds: stats.average_elapsed_seconds,
                success_rate: stats.success_rate,
            }),
            next_cursor: page.next_cursor.unwrap_or_default(),
        }))
    }

    type WatchRunStream = WatchStream;

    async fn watch_run(
        &self,
        req: Request<pb::WatchRunRequest>,
    ) -> Result<Response<Self::WatchRunStream>, Status> {
        let tenant = auth::tenant(&req)?;
        let run_id = parse_id(&req.get_ref().run_id)?;
        let pool = self.state.pool.clone();
        // Subscribe before the first read so no change is missed.
        let mut events = self.state.events.subscribe();
        let first = load_state(&pool, tenant, run_id)
            .await?
            .ok_or_else(|| Status::not_found("run not found"))?;

        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(async move {
            let mut last = first;
            if tx
                .send(Ok(pb::WatchRunResponse {
                    state: Some(last.clone()),
                }))
                .await
                .is_err()
            {
                return;
            }
            while !is_final(&last) {
                // Wait for an event of this run, the fallback tick, or the client leaving.
                let deadline = tokio::time::sleep(WATCH_FALLBACK);
                tokio::pin!(deadline);
                loop {
                    tokio::select! {
                        event = events.recv() => match event {
                            Ok(id) if id == run_id => break,
                            Ok(_) => continue,
                            Err(broadcast::error::RecvError::Lagged(_)) => break,
                            Err(broadcast::error::RecvError::Closed) => {}
                        },
                        _ = &mut deadline => break,
                        _ = tx.closed() => return,
                    }
                }
                let state = match load_state(&pool, tenant, run_id).await {
                    Ok(Some(state)) => state,
                    Ok(None) => return, // deleted meanwhile
                    Err(status) => {
                        let _ = tx.send(Err(status)).await;
                        return;
                    }
                };
                if state != last {
                    if tx
                        .send(Ok(pb::WatchRunResponse {
                            state: Some(state.clone()),
                        }))
                        .await
                        .is_err()
                    {
                        return;
                    }
                    last = state;
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(rx))))
    }

    async fn get_node_data(
        &self,
        req: Request<pb::GetNodeDataRequest>,
    ) -> Result<Response<pb::GetNodeDataResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let req = req.into_inner();
        let run_id = parse_id(&req.run_id)?;
        let side = match pb::DataSide::try_from(req.side) {
            Ok(pb::DataSide::Input) => application::Side::Input,
            Ok(pb::DataSide::Output) => application::Side::Output,
            _ => return Err(Status::invalid_argument("side must be INPUT or OUTPUT")),
        };
        let limit = if req.limit <= 0 {
            DEFAULT_PAGE
        } else {
            req.limit.min(MAX_PAGE)
        };
        let offset = req.offset.max(0);
        let data = application::node_data(
            &self.state.pool,
            &self.state.registry,
            tenant,
            application::Page {
                run: run_id,
                node: &req.node_id,
                side,
                source: &req.source_node_id,
                port: &req.source_port,
                offset,
                limit: limit.into(),
                max_item_bytes: None,
            },
        )
        .await
        .map_err(app_err)?;
        let into_source = |source: application::Source| pb::DataSource {
            node_id: source.node_id,
            port: source.port,
            to_port: source.to_port,
            item_count: source.item_count,
        };
        Ok(Response::new(pb::GetNodeDataResponse {
            sources: data.sources.into_iter().map(into_source).collect(),
            selected: data.selected.map(into_source),
            items_json: data.items.to_string(),
            total: data.total,
            offset,
            status: data
                .node_state
                .as_ref()
                .map(|s| s.status.as_str().to_owned())
                .unwrap_or_default(),
            error: data.node_state.and_then(|s| s.error).unwrap_or_default(),
            data_discarded: data.data_discarded,
            node_disabled: data.node_disabled,
        }))
    }
}
