use std::time::Duration;

use rustmation_app::{flows, runs};
use rustmation_assistant::{self as plan, Purpose};
use rustmation_credentials::Address;
use rustmation_db::{Uuid, assistant as jobs, credentials};
use rustmation_engine::FlowDefinition;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use super::{
    app_err,
    convert::{definition_from_pb, definition_to_pb},
    db_err, parse_id,
    pb::{self, assistant_service_server::AssistantService},
};
use crate::{AppState, auth};

pub struct AssistantApi {
    state: AppState,
}

impl AssistantApi {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }

    async fn run_context(
        &self,
        tenant: Uuid,
        flow: Uuid,
        input: &pb::ChatRequest,
        include_data: bool,
    ) -> Result<Option<Value>, Status> {
        if input.run_id.is_empty() {
            return Ok(None);
        }
        let run = parse_id(&input.run_id)?;
        let Some((run, nodes)) = runs::state(&self.state.pool, tenant, run)
            .await
            .map_err(app_err)?
            .filter(|(run, _)| run.flow_id == flow)
        else {
            return Err(Status::not_found("execution not found for this flow"));
        };
        let focus = if input.node_id.is_empty() {
            nodes
                .iter()
                .find(|node| node.status == rustmation_db::RunStatus::Failed)
                .map(|node| node.node_id.as_str())
        } else {
            Some(input.node_id.as_str())
        };
        let sample = if let Some(node) = focus.filter(|_| include_data) {
            let page = runs::node_data(
                &self.state.pool,
                &self.state.registry,
                tenant,
                runs::Page {
                    run: run.id,
                    node,
                    side: runs::Side::Input,
                    source: "",
                    port: "",
                    offset: 0,
                    limit: 1,
                    max_item_bytes: Some(2048),
                },
            )
            .await
            .map_err(app_err)?;
            page.items
        } else {
            Value::Null
        };
        let node_statuses: Vec<_> = nodes
            .iter()
            .take(100)
            .map(|node| {
                json!({
                    "id": node.node_id,
                    "status": node.status.as_str(),
                    "error": node.error.as_deref().map(|message| clip(message, 512)),
                })
            })
            .collect();
        Ok(Some(json!({
            "status": run.status.as_str(), "error": run.error.as_deref().map(|message| clip(message, 512)),
            "nodes": node_statuses, "focus": focus, "input_sample": sample,
        })))
    }
}

fn clip(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

fn settings(row: jobs::Settings) -> pb::AssistantSettings {
    pb::AssistantSettings {
        credential_id: row
            .credential_id
            .map(|id| id.to_string())
            .unwrap_or_default(),
        model: row.model,
        include_run_data: row.include_run_data,
    }
}

fn snapshot_hash(name: &str, draft: &FlowDefinition) -> sha2::digest::Output<Sha256> {
    Sha256::digest(serde_json::to_vec(&(name, draft)).expect("flow serializes"))
}

fn proposed_draft(
    registry: &rustmation_nodes::Registry,
    mut base: pb::Flow,
    draft: &FlowDefinition,
    operations: Vec<flows::Patch>,
) -> Result<pb::Flow, plan::Error> {
    let (name, graph) = plan::proposal(registry, &base.name, draft, operations)?;
    let (nodes, edges) = definition_to_pb(graph);
    base.name = name;
    base.nodes = nodes;
    base.edges = edges;
    Ok(base)
}

fn decode(row: jobs::Status) -> Result<plan::Result, Status> {
    let result = row
        .result
        .ok_or_else(|| Status::failed_precondition("proposal is unavailable"))?;
    serde_json::from_value(result.0)
        .map_err(|_| Status::internal("could not load assistant result"))
}

#[tonic::async_trait]
impl AssistantService for AssistantApi {
    async fn get_assistant_settings(
        &self,
        request: Request<pb::GetAssistantSettingsRequest>,
    ) -> Result<Response<pb::GetAssistantSettingsResponse>, Status> {
        auth::session_user(&request)?;
        let tenant = auth::tenant(&request)?;
        let row = jobs::settings(&self.state.pool, tenant)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::GetAssistantSettingsResponse {
            settings: Some(settings(row)),
        }))
    }

    async fn save_assistant_settings(
        &self,
        request: Request<pb::SaveAssistantSettingsRequest>,
    ) -> Result<Response<pb::SaveAssistantSettingsResponse>, Status> {
        auth::session_user(&request)?;
        let tenant = auth::tenant(&request)?;
        let input = request
            .into_inner()
            .settings
            .ok_or_else(|| Status::invalid_argument("settings are required"))?;
        let credential_id = if input.credential_id.is_empty() {
            None
        } else {
            let credential = parse_id(&input.credential_id)?;
            let kind = credentials::get(&self.state.pool, Address { tenant, credential })
                .await
                .map_err(db_err)?
                .ok_or_else(|| Status::not_found("AI credential not found"))?
                .kind;
            if !rustmation_ai::CHAT_CREDENTIALS.contains(&kind.as_str()) {
                return Err(Status::invalid_argument("select an AI provider credential"));
            }
            Some(credential)
        };
        let model = input.model.trim().to_owned();
        if model.len() > 200 {
            return Err(Status::invalid_argument("model name exceeds 200 bytes"));
        }
        let row = jobs::Settings {
            credential_id,
            model,
            include_run_data: input.include_run_data,
        };
        jobs::save_settings(&self.state.pool, tenant, &row)
            .await
            .map_err(db_err)?;
        Ok(Response::new(pb::SaveAssistantSettingsResponse {
            settings: Some(settings(row)),
        }))
    }

    type ChatStream = ReceiverStream<Result<pb::ChatResponse, Status>>;

    async fn chat(
        &self,
        request: Request<pb::ChatRequest>,
    ) -> Result<Response<Self::ChatStream>, Status> {
        let user = auth::session_user(&request)?;
        let tenant = auth::tenant(&request)?;
        let input = request.into_inner();
        let base = input
            .draft
            .as_ref()
            .ok_or_else(|| Status::invalid_argument("draft is required"))?;
        let flow = parse_id(&base.id)?;
        let draft = definition_from_pb(base)?;
        let purpose = match pb::AssistantPurpose::try_from(input.purpose) {
            Ok(pb::AssistantPurpose::Edit) => Purpose::Edit,
            Ok(pb::AssistantPurpose::Explain) => Purpose::Explain,
            Ok(pb::AssistantPurpose::Expression) => Purpose::Expression,
            Ok(pb::AssistantPurpose::Configure) => Purpose::Configure,
            _ => return Err(Status::invalid_argument("select an assistant purpose")),
        };
        let allow_patch = matches!(purpose, Purpose::Edit | Purpose::Configure);
        let pool = &self.state.pool;
        // Verify the flow before fetching a documentation URL or queuing model work.
        flows::get(pool, tenant, flow).await.map_err(app_err)?;
        let settings = jobs::settings(pool, tenant).await.map_err(db_err)?;
        let credential = settings
            .credential_id
            .ok_or_else(|| Status::failed_precondition("configure an assistant credential"))?;
        if self.state.credential_key.is_none() {
            return Err(Status::failed_precondition(
                "encrypted credentials are unavailable",
            ));
        }
        let run = self
            .run_context(tenant, flow, &input, settings.include_run_data)
            .await?;
        let docs = if matches!(purpose, Purpose::Configure)
            && !input.documentation_url.trim().is_empty()
        {
            Some(
                plan::fetch_documentation(input.documentation_url.trim())
                    .await
                    .map_err(|error| Status::invalid_argument(error.to_string()))?,
            )
        } else {
            None
        };
        let history = input
            .history
            .iter()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .filter(|turn| matches!(turn.role.as_str(), "user" | "assistant"))
            .map(|turn| json!({"role": turn.role, "text": clip(&turn.text, 2048)}))
            .collect();
        let draft_hash = snapshot_hash(&base.name, &draft);
        let registry = self.state.tenant_nodes(tenant, None).await?;
        let prompt = plan::prompt(
            &registry,
            &plan::Request {
                purpose,
                prompt: input.prompt,
                name: base.name.clone(),
                draft: draft.clone(),
                run,
                documentation: docs,
                history,
            },
        )
        .map_err(|error| Status::invalid_argument(error.to_string()))?;
        let job = jobs::submit(
            pool,
            jobs::Submit {
                tenant,
                user,
                flow,
                credential,
                model: &settings.model,
                draft_hash: draft_hash.as_slice(),
                prompt: &prompt,
                allow_patch,
            },
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| Status::resource_exhausted("too many pending assistant requests"))?;
        let pool = pool.clone();
        let base = base.clone();
        let (sender, receiver) = mpsc::channel(4);
        tokio::spawn(async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(85);
            let mut last = String::new();
            loop {
                let result = match jobs::status(&pool, tenant, user, job).await {
                    Ok(Some(row)) => {
                        if row.status == last {
                            None
                        } else {
                            last.clone_from(&row.status);
                            Some(event(&registry, job, row, &base, &draft))
                        }
                    }
                    Ok(None) => Some(Err(Status::not_found("assistant request no longer exists"))),
                    Err(error) => Some(Err(db_err(error))),
                };
                if let Some(result) = result {
                    let done = result.as_ref().map_or(true, |r| {
                        matches!(r.status.as_str(), "succeeded" | "failed")
                    });
                    if sender.send(result).await.is_err() || done {
                        return;
                    }
                }
                tokio::select! {
                    _ = sender.closed() => return,
                    _ = tokio::time::sleep_until(deadline) => {
                        let _ = sender.send(Err(Status::deadline_exceeded("assistant request timed out"))).await;
                        return;
                    }
                    _ = tokio::time::sleep(Duration::from_millis(300)) => {}
                }
            }
        });
        Ok(Response::new(ReceiverStream::new(receiver)))
    }

    async fn apply_proposal(
        &self,
        request: Request<pb::ApplyProposalRequest>,
    ) -> Result<Response<pb::ApplyProposalResponse>, Status> {
        let user = auth::session_user(&request)?;
        let tenant = auth::tenant(&request)?;
        let input = request.into_inner();
        let job = parse_id(&input.job_id)?;
        let base = input
            .draft
            .ok_or_else(|| Status::invalid_argument("draft is required"))?;
        let draft = definition_from_pb(&base)?;
        let row = jobs::status(&self.state.pool, tenant, user, job)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("assistant proposal not found"))?;
        if row.flow_id != parse_id(&base.id)? {
            return Err(Status::not_found(
                "assistant proposal not found for this flow",
            ));
        }
        if row.draft_hash != snapshot_hash(&base.name, &draft).as_slice() {
            return Err(Status::failed_precondition(
                "the draft changed; request a fresh proposal",
            ));
        }
        let result = decode(row)?;
        if result.reply.operations.is_empty() {
            return Err(Status::failed_precondition(
                "assistant response did not propose a change",
            ));
        }
        let registry = self.state.tenant_nodes(tenant, None).await?;
        let draft = proposed_draft(&registry, base, &draft, result.reply.operations)
            .map_err(|error| Status::invalid_argument(error.to_string()))?;
        Ok(Response::new(pb::ApplyProposalResponse {
            draft: Some(draft),
        }))
    }
}

fn event(
    registry: &rustmation_nodes::Registry,
    id: Uuid,
    row: jobs::Status,
    base: &pb::Flow,
    draft: &FlowDefinition,
) -> Result<pb::ChatResponse, Status> {
    let mut response = pb::ChatResponse {
        job_id: id.to_string(),
        status: row.status.clone(),
        message: row.error.clone().unwrap_or_default(),
        ..Default::default()
    };
    if row.status == "succeeded" {
        let result = decode(row)?;
        response.message = result.reply.answer;
        response.expression = result
            .reply
            .expression
            .filter(|expression| expression.len() <= 16_384)
            .unwrap_or_default();
        if !result.reply.operations.is_empty() {
            match proposed_draft(registry, base.clone(), draft, result.reply.operations) {
                Ok(draft) => response.proposal = Some(draft),
                Err(error) => {
                    response
                        .message
                        .push_str(&format!("\n\nThe proposed draft did not validate: {error}"));
                }
            }
        }
    }
    Ok(response)
}
