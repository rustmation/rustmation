use std::{collections::HashMap, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use rustmation_api_proto::{
    DataPolicy, DataSide, Flow, FlowSettings, GetFlowTriggersRequest, GetNodeDataRequest,
    ListRunTraceRequest, LoginRequest, SaveFlowRequest, StartRunRequest, SwitchTenantRequest,
    auth_service_client::AuthServiceClient, flow_service_client::FlowServiceClient,
    run_service_client::RunServiceClient, team_service_client::TeamServiceClient,
};
use sqlx::PgPool;
use tokio::sync::{mpsc, oneshot};
use tonic::{
    Request,
    metadata::AsciiMetadataValue,
    transport::{Channel, Endpoint},
};
use uuid::Uuid;

use crate::{Capture, StoragePolicy, scenarios::Scenario};

type Pending = (Uuid, oneshot::Sender<Result<f64>>);

#[derive(Clone)]
pub struct Rustmation {
    channel: Channel,
    auth: AsciiMetadataValue,
    pub flow: Uuid,
    pub tenant: Uuid,
    webhook_url: Option<String>,
    draft: Option<std::sync::Arc<Flow>>,
    completions: mpsc::Sender<Pending>,
}

impl Rustmation {
    pub async fn setup(args: &crate::Run, db: PgPool) -> Result<Self> {
        let channel = Endpoint::from_shared(args.url.clone())?
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .connect()
            .await?;
        let login = AuthServiceClient::new(channel.clone())
            .login(LoginRequest {
                email: args.email.clone(),
                password: args.password.clone(),
                browser_session: false,
            })
            .await?
            .into_inner();
        let auth: AsciiMetadataValue = format!("Bearer {}", login.token).parse()?;
        let tenant = if let Some(tenant) = args.tenant {
            TeamServiceClient::new(channel.clone())
                .switch_tenant(with_auth(
                    &auth,
                    SwitchTenantRequest {
                        tenant_id: tenant.to_string(),
                    },
                ))
                .await?;
            tenant
        } else {
            login
                .user
                .context("missing user in Login response")?
                .tenant_id
                .parse()?
        };
        let mock_url = if args.scenario.fork() || args.scenario == Scenario::WideFork {
            &args.delayed_mock_url
        } else {
            &args.mock_url
        };
        let mut flow = args.scenario.flow(String::new(), mock_url);
        let webhook_path = (args.scenario.webhook() && args.capture.is_none())
            .then(|| format!("bench/{}", Uuid::new_v4()));
        if let Some(path) = &webhook_path {
            flow.nodes[0].r#type = "trigger.webhook".into();
            flow.nodes[0].config_json = serde_json::json!({"path": path}).to_string();
        }
        flow.settings = Some(FlowSettings {
            parallel_nodes: args.parallel_nodes,
            data_policy: match args.data_policy {
                StoragePolicy::Full => DataPolicy::Full,
                StoragePolicy::OnError => DataPolicy::OnError,
                StoragePolicy::None => DataPolicy::None,
            }
            .into(),
            ..Default::default()
        });
        let request = with_auth(
            &auth,
            SaveFlowRequest {
                flow: Some(flow),
                ..Default::default()
            },
        );
        let mut flows = FlowServiceClient::new(channel.clone());
        let saved = flows
            .save_flow(request)
            .await?
            .into_inner()
            .flow
            .context("missing flow in SaveFlow response")?;
        let flow: Uuid = saved.id.parse()?;
        let webhook_url = if let Some(path) = webhook_path {
            let request = with_auth(
                &auth,
                GetFlowTriggersRequest {
                    flow_id: flow.to_string(),
                },
            );
            let triggers = flows.get_flow_triggers(request).await?.into_inner();
            Some(format!(
                "{}/webhook/{}/{}",
                args.url, triggers.tenant_slug, path
            ))
        } else {
            None
        };
        let (completions, receiver) = mpsc::channel(2048);
        tokio::spawn(observe(db, tenant, flow, receiver));
        Ok(Self {
            channel,
            auth,
            flow,
            tenant,
            webhook_url,
            draft: args.capture.map(|_| std::sync::Arc::new(saved)),
            completions,
        })
    }

    pub async fn trigger(&self, http: &reqwest::Client, input: &str) -> Result<Uuid> {
        if let Some(url) = &self.webhook_url {
            #[derive(serde::Deserialize)]
            struct WebhookResponse {
                run_id: Uuid,
            }
            let response = http
                .post(url)
                .header("content-type", "application/json")
                .body(input.to_owned())
                .send()
                .await?
                .error_for_status()?;
            return Ok(response.json::<WebhookResponse>().await?.run_id);
        }
        let request = with_auth(
            &self.auth,
            StartRunRequest {
                flow_id: self.flow.to_string(),
                input_json: input.to_owned(),
                draft: self.draft.as_deref().cloned(),
                trigger_node_id: String::new(),
                ..Default::default()
            },
        );
        Ok(RunServiceClient::new(self.channel.clone())
            .start_run(request)
            .await?
            .into_inner()
            .run_id
            .parse()?)
    }

    pub async fn completion(&self, id: Uuid) -> Result<f64> {
        let (send, receive) = oneshot::channel();
        self.completions
            .send((id, send))
            .await
            .context("completion observer stopped")?;
        receive.await.context("completion observer stopped")?
    }

    pub async fn trace(&self, id: Uuid, capture: Capture) -> Result<()> {
        let response = RunServiceClient::new(self.channel.clone())
            .list_run_trace(with_auth(
                &self.auth,
                ListRunTraceRequest {
                    run_id: id.to_string(),
                    ..Default::default()
                },
            ))
            .await?
            .into_inner();
        ensure!(
            response.detailed == matches!(capture, Capture::Detailed),
            "unexpected trace capture mode; check the server's RUSTMATION_EDITOR_TRACE_DETAIL setting"
        );
        Ok(())
    }

    pub async fn page(&self, run: Uuid, scenario: Scenario) -> Result<()> {
        let request = with_auth(
            &self.auth,
            GetNodeDataRequest {
                run_id: run.to_string(),
                node_id: "start".into(),
                side: DataSide::Output.into(),
                limit: 50,
                ..Default::default()
            },
        );
        let page = RunServiceClient::new(self.channel.clone())
            .get_node_data(request)
            .await?
            .into_inner();
        let items: Vec<serde_json::Value> = serde_json::from_str(&page.items_json)?;
        ensure!(
            page.total == 100_000 && items.len() == 50,
            "{scenario:?}: unexpected output page"
        );
        Ok(())
    }
}

fn with_auth<T>(auth: &AsciiMetadataValue, message: T) -> Request<T> {
    let mut request = Request::new(message);
    request.metadata_mut().insert("authorization", auth.clone());
    request
}

async fn observe(db: PgPool, tenant: Uuid, flow: Uuid, mut receiver: mpsc::Receiver<Pending>) {
    let mut waiting = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_millis(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            next = receiver.recv() => {
                let Some((id, send)) = next else { break };
                waiting.insert(id, send);
            }
            _ = tick.tick() => {
                waiting.retain(|_, send| !send.is_closed());
                if waiting.is_empty() {
                    continue;
                }
                let ids: Vec<_> = waiting.keys().copied().collect();
                let rows = sqlx::query_as::<_, (Uuid, String, Option<String>, f64)>(
                    "SELECT id, status::text, error,
                            extract(epoch FROM finished_at - created_at)::float8 * 1000
                     FROM runs WHERE tenant_id = $1 AND flow_id = $2
                       AND id = ANY($3) AND finished_at IS NOT NULL",
                )
                .bind(tenant).bind(flow).bind(ids).fetch_all(&db).await;
                match rows {
                    Ok(rows) => for (id, status, error, ms) in rows {
                        if let Some(send) = waiting.remove(&id) {
                            let _ = send.send(result(status, error, ms));
                        }
                    },
                    Err(error) => for (_, send) in waiting.drain() {
                        let _ = send.send(Err(anyhow::anyhow!("querying run completion: {error}")));
                    },
                }
            }
        }
    }
}

fn result(status: String, error: Option<String>, ms: f64) -> Result<f64> {
    if status != "succeeded" {
        bail!("run {status}: {}", error.unwrap_or_default());
    }
    Ok(ms)
}
