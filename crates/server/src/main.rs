mod api;
mod auth;
mod mcp_oauth;
mod oauth_callback;
mod oidc_login;
mod webhooks;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use axum::{
    Router, middleware,
    routing::{any, get, post},
};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use clap::{Parser, Subcommand};
use tokio_util::sync::CancellationToken;
use wormation_auth::RateLimiter;
use wormation_credentials::SealKey;
use wormation_db::PgPool;
use wormation_db::retention::{self, DataPolicy};
use wormation_nodes::{BuiltinOptions, Registry};
use wormation_observability as observability;

#[derive(Debug, Parser)]
#[command(version, about = "Wormation control-plane server")]
struct Cli {
    #[arg(long, env = "DATABASE_URL", global = true, hide_env_values = true)]
    database_url: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    serve: ServeArgs,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the API server (default).
    Serve,
    /// Run the API server and worker together.
    All,
    /// Package or test a WASM node locally without a database.
    Plugin {
        #[command(subcommand)]
        action: wormation_plugin_host::cli::Command,
    },
    /// Manage local users.
    User {
        #[command(subcommand)]
        action: UserCommand,
    },
    /// Show or change a tenant's execution data defaults.
    ExecutionData {
        #[arg(long, default_value = "default")]
        tenant: String,
        #[arg(long, value_enum)]
        policy: Option<PolicyArg>,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        retention_days: Option<i32>,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        max_runs_per_flow: Option<i32>,
    },
    /// Limit concurrently running jobs for a tenant. Zero removes the limit.
    Concurrency {
        #[arg(long, default_value = "default")]
        tenant: String,
        #[arg(long, value_parser = clap::value_parser!(i32).range(0..=10000))]
        max_running: i32,
    },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum PolicyArg {
    Full,
    OnError,
    None,
}

impl From<PolicyArg> for DataPolicy {
    fn from(value: PolicyArg) -> Self {
        match value {
            PolicyArg::Full => Self::Full,
            PolicyArg::OnError => Self::OnError,
            PolicyArg::None => Self::None,
        }
    }
}

#[derive(Debug, Subcommand)]
enum UserCommand {
    /// Create a user. The password is read from WORMATION_USER_PASSWORD or
    /// prompted for.
    Create {
        #[arg(long)]
        email: String,
        #[arg(long, default_value = "")]
        name: String,
        /// Tenant slug.
        #[arg(long, default_value = "default")]
        tenant: String,
    },
}

#[derive(Debug, clap::Args)]
struct ServeArgs {
    #[arg(long, env = "WORMATION_LISTEN", default_value = "0.0.0.0:8080")]
    listen: SocketAddr,
    #[arg(long, env = "WORMATION_DB_MAX_CONNECTIONS", default_value_t = 10)]
    db_max_connections: u32,
    /// Offer the Shell Execute node (workers need the same flag).
    #[arg(long, env = "WORMATION_ENABLE_SHELL_NODE", default_value_t = false)]
    enable_shell_node: bool,
    #[arg(long, env = "WORMATION_ENABLE_VECTOR_STORE", default_value_t = false)]
    enable_vector_store: bool,
    /// Local JSON file of operator-approved SSH commands.
    #[arg(long, env = "WORMATION_SSH_COMMANDS_FILE")]
    ssh_commands_file: Option<PathBuf>,
    /// Creates this user on startup when no user exists yet.
    #[arg(long, env = "WORMATION_BOOTSTRAP_ADMIN_EMAIL")]
    bootstrap_admin_email: Option<String>,
    #[arg(
        long,
        env = "WORMATION_BOOTSTRAP_ADMIN_PASSWORD",
        hide_env_values = true
    )]
    bootstrap_admin_password: Option<String>,
    #[arg(long, env = "WORMATION_CREDENTIALS_PUBLIC_KEY")]
    credential_public_key: Option<String>,
    /// External server base URL used for OAuth authorization callbacks.
    #[arg(long, env = "WORMATION_PUBLIC_BASE_URL")]
    public_base_url: Option<String>,
    #[arg(long, env = "WORMATION_WEBHOOK_MAX_BODY_BYTES", default_value_t = 10 * 1024 * 1024)]
    webhook_max_body_bytes: usize,
    /// Record detailed timing for draft and one-use webhook test runs.
    #[arg(long, env = "WORMATION_EDITOR_TRACE_DETAIL", default_value_t = false)]
    editor_trace_detail: bool,
    /// External hostnames or host:port authorities allowed to reach /mcp.
    #[arg(long, env = "WORMATION_MCP_ALLOWED_HOSTS", value_delimiter = ',')]
    mcp_allowed_hosts: Vec<String>,
}

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub registry: Registry,
    pub plugins: wormation_plugin_host::tenant::Catalog,
    pub events: wormation_app::events::RunEvents,
    pub login_limiter: Arc<RateLimiter>,
    pub credential_key: Option<Arc<SealKey>>,
    pub oauth_redirect: Option<url::Url>,
    pub oidc: Option<Arc<wormation_auth::oidc::Provider>>,
    pub public_url: Option<url::Url>,
    pub webhook_max_body_bytes: usize,
    pub editor_trace_detail: bool,
    pub webhook_auth_slots: Arc<tokio::sync::Semaphore>,
    pub node_preview_slots: Arc<tokio::sync::Semaphore>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok(); // local .env for development
    let cli = Cli::parse();
    let provider = observability::init("wormation-server")?;
    let result = run(cli).await;
    observability::flush(provider).await;
    result
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    if let Some(Command::Plugin { action }) = &cli.command {
        return wormation_plugin_host::cli::run(action).await;
    }
    let database_url = cli
        .database_url
        .context("DATABASE_URL (or --database-url) is required")?;
    let pool = wormation_db::connect(&database_url, cli.serve.db_max_connections)
        .await
        .context("connecting to Postgres")?;
    wormation_db::migrate(&pool)
        .await
        .context("running migrations")?;

    match cli.command {
        Some(Command::Plugin { .. }) => {
            unreachable!("local plugin commands do not connect to the database")
        }
        None | Some(Command::Serve) => {
            serve(pool, cli.serve, observability::shutdown_signal()).await
        }
        Some(Command::All) => {
            let shutdown = CancellationToken::new();
            let signal = shutdown.clone();
            let signal_task = tokio::spawn(async move {
                observability::shutdown_signal().await;
                signal.cancel();
            });
            let worker = wormation_worker::embedded(
                database_url,
                cli.serve.enable_shell_node,
                cli.serve.enable_vector_store,
                cli.serve.ssh_commands_file.clone(),
                shutdown.clone(),
            );
            let api = serve(pool, cli.serve, shutdown.clone().cancelled_owned());
            tokio::pin!(worker, api);
            let result = tokio::select! {
                result = &mut worker => {
                    shutdown.cancel();
                    result.and(api.await)
                }
                result = &mut api => {
                    shutdown.cancel();
                    result.and(worker.await)
                }
            };
            signal_task.abort();
            result
        }
        Some(Command::User { action }) => user_command(&pool, action).await,
        Some(Command::Concurrency {
            tenant,
            max_running,
        }) => {
            let id = wormation_db::users::tenant_by_slug(&pool, &tenant)
                .await?
                .with_context(|| format!("tenant `{tenant}` does not exist"))?;
            wormation_db::queue::set_tenant_concurrency(
                &pool,
                id,
                (max_running > 0).then_some(max_running),
            )
            .await?;
            println!("{tenant}: max_running={max_running} (0 = unlimited)");
            Ok(())
        }
        Some(Command::ExecutionData {
            tenant,
            policy,
            retention_days,
            max_runs_per_flow,
        }) => {
            let id = wormation_db::users::tenant_by_slug(&pool, &tenant)
                .await?
                .with_context(|| format!("tenant `{tenant}` does not exist"))?;
            let settings =
                if policy.is_some() || retention_days.is_some() || max_runs_per_flow.is_some() {
                    retention::set_tenant_settings(
                        &pool,
                        id,
                        policy.map(Into::into),
                        retention_days,
                        max_runs_per_flow,
                    )
                    .await?
                } else {
                    retention::tenant_settings(&pool, id)
                        .await?
                        .context("tenant no longer exists")?
                };
            println!(
                "{tenant}: policy={}, retention_days={}, max_runs_per_flow={}",
                settings.data_policy.as_str(),
                settings.retention_days,
                settings.max_runs_per_flow,
            );
            Ok(())
        }
    }
}

async fn user_command(pool: &PgPool, action: UserCommand) -> anyhow::Result<()> {
    match action {
        UserCommand::Create {
            email,
            name,
            tenant,
        } => {
            let password = match std::env::var("WORMATION_USER_PASSWORD") {
                Ok(p) if !p.is_empty() => p,
                _ => {
                    let first = rpassword::prompt_password("Password: ")?;
                    if rpassword::prompt_password("Repeat password: ")? != first {
                        bail!("passwords do not match");
                    }
                    first
                }
            };
            let user = wormation_auth::create_user(pool, &tenant, &email, &name, &password).await?;
            println!("created user {} ({})", user.email, user.id);
            Ok(())
        }
    }
}

async fn serve(
    pool: PgPool,
    config: ServeArgs,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    // Empty values (e.g. unset variables passed through by compose) mean "off".
    if let (Some(email), Some(password)) = (
        non_empty(&config.bootstrap_admin_email),
        non_empty(&config.bootstrap_admin_password),
    ) && wormation_auth::bootstrap_admin(&pool, email, password)
        .await
        .context("creating bootstrap admin")?
    {
        tracing::info!(%email, "created bootstrap admin user");
    }
    if wormation_db::users::count(&pool).await? == 0 {
        tracing::warn!(
            "no users exist; create one with `wormation-server user create --email …` \
             or set WORMATION_BOOTSTRAP_ADMIN_EMAIL/_PASSWORD"
        );
    }

    let mut registry = Registry::with_builtins(&BuiltinOptions {
        enable_shell: config.enable_shell_node,
        enable_vector_store: config.enable_vector_store,
        binary_store: Some(Arc::new(wormation_integrations::PostgresBinaryStore(
            pool.clone(),
        ))),
        ..Default::default()
    });
    let ssh_commands =
        wormation_integrations::SshCommands::from_file(config.ssh_commands_file.as_deref())
            .map_err(anyhow::Error::msg)
            .context("loading SSH command approvals")?;
    wormation_integrations::register(&mut registry, pool.clone(), ssh_commands);
    wormation_plugin_host::load_directory(
        &mut registry,
        wormation_nodes::HttpOptions {
            deny_private_networks: true,
        },
    )
    .context("loading server plugin directory")?;
    let public_url = non_empty(&config.public_base_url)
        .map(url::Url::parse)
        .transpose()?;
    let oidc = oidc_login::configured(&pool, public_url.as_ref()).await?;
    let state = AppState {
        registry,
        plugins: wormation_plugin_host::tenant::Catalog::default(),
        events: wormation_app::events::RunEvents::start(pool.clone()),
        login_limiter: Arc::new(RateLimiter::new(10, Duration::from_secs(300))),
        credential_key: non_empty(&config.credential_public_key)
            .map(SealKey::from_hex)
            .transpose()?
            .map(Arc::new),
        oauth_redirect: non_empty(&config.public_base_url)
            .map(oauth_callback::redirect_url)
            .transpose()?,
        oidc,
        public_url,
        webhook_max_body_bytes: config.webhook_max_body_bytes,
        editor_trace_detail: config.editor_trace_detail,
        webhook_auth_slots: Arc::new(tokio::sync::Semaphore::new(8)),
        node_preview_slots: Arc::new(tokio::sync::Semaphore::new(8)),
        pool,
    };

    // Prune expired installation records hourly.
    {
        let pool = state.pool.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(3600));
            loop {
                tick.tick().await;
                if let Err(err) = wormation_db::sessions::delete_expired(&pool).await {
                    tracing::warn!(%err, "pruning sessions failed");
                }
                if let Err(err) = wormation_db::credential_jobs::prune(&pool).await {
                    tracing::warn!(%err, "pruning credential jobs failed");
                }
                if let Err(err) = wormation_db::mcp_oauth::prune(&pool).await {
                    tracing::warn!(%err, "pruning expired MCP authorizations failed");
                }
                if let Err(err) = wormation_db::mcp_workflows::prune_results(&pool, 1000).await {
                    tracing::warn!(%err, "pruning expired MCP workflow results failed");
                }
                if let Err(err) = wormation_db::git_sync::prune(&pool).await {
                    tracing::warn!(%err, "pruning Git sync jobs failed");
                }
                if let Err(err) = wormation_db::workers::prune(&pool).await {
                    tracing::warn!(%err, "pruning worker registrations failed");
                }
            }
        });
    }

    let pruner = tokio::spawn(prune_execution_history(state.pool.clone()));
    let scheduler = tokio::spawn(schedule_triggers(state.pool.clone()));
    let (health_reporter, health_service) = tonic_health::server::health_reporter();
    health_reporter
        .set_serving::<api::FlowServiceServer<api::FlowApi>>()
        .await;

    // gRPC services, reachable from browsers through the gRPC-Web layer.
    // `require_auth` sits inside the gRPC-Web layer so it sees every call.
    let grpc = tonic::service::Routes::new(health_service)
        .add_service(api::AuthServiceServer::new(api::AuthApi::new(
            state.clone(),
        )))
        .add_service(api::FlowServiceServer::new(api::FlowApi::new(
            state.clone(),
        )))
        .add_service(api::FlowPackageServiceServer::new(api::FlowPackageApi(
            state.clone(),
        )))
        .add_service(api::SystemServiceServer::new(api::SystemApi::new(
            state.pool.clone(),
            state.credential_key.as_deref(),
        )))
        .add_service(api::TeamServiceServer::new(api::TeamApi(state.clone())))
        .add_service(api::TableServiceServer::new(api::TableApi(state.clone())))
        .add_service(api::VersionServiceServer::new(api::VersionApi(
            state.clone(),
        )))
        .add_service(api::CredentialServiceServer::new(api::CredentialApi::new(
            state.clone(),
        )))
        .add_service(api::AssistantServiceServer::new(api::AssistantApi::new(
            state.clone(),
        )))
        .add_service(api::RunServiceServer::new(api::RunApi::new(state.clone())))
        .add_service(api::WorkflowEndpointServiceServer::new(
            api::WorkflowEndpointApi(state.clone()),
        ))
        .add_service(
            api::PluginServiceServer::new(api::PluginApi::new(state.clone()))
                .max_decoding_message_size(25 * 1024 * 1024),
        )
        .into_axum_router()
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ))
        .layer(tonic_web::GrpcWebLayer::new());

    let mcp = wormation_mcp::router_with_resource(
        state.pool.clone(),
        state.registry.clone(),
        state.events.clone(),
        config
            .mcp_allowed_hosts
            .into_iter()
            .map(|host| host.trim().to_owned())
            .filter(|host| !host.is_empty())
            .collect(),
        state.public_url.as_ref().and_then(mcp_oauth::resource),
        state.editor_trace_detail,
    );
    let app = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/readyz", get(ready))
        .route("/metrics", get(metrics))
        .route("/oauth/callback", get(oauth_callback::callback))
        .route("/auth/oidc", get(oidc_login::info))
        .route("/auth/oidc/start", get(oidc_login::start))
        .route("/auth/oidc/callback", get(oidc_login::callback))
        .merge(mcp_oauth::router())
        .route("/hooks/{flow_id}", post(webhooks::legacy))
        .route("/webhook/{tenant}/{*path}", any(webhooks::webhook))
        .route(
            "/webhook-test/{tenant}/{token}/{*path}",
            any(webhooks::test),
        )
        .with_state(state)
        .merge(grpc)
        .merge(mcp)
        .layer(middleware::from_fn(observability::trace_request));

    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    tracing::info!(addr = %config.listen, "server listening");
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;
    pruner.abort();
    scheduler.abort();
    result?;
    Ok(())
}

async fn ready(State(state): State<AppState>) -> StatusCode {
    let check = sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.pool);
    match tokio::time::timeout(Duration::from_secs(1), check).await {
        Ok(Ok(1)) => StatusCode::OK,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

async fn schedule_triggers(pool: PgPool) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        if let Err(err) = wormation_db::triggers::fire_due(&pool).await {
            tracing::warn!(%err, "could not schedule due triggers");
        }
    }
}

fn non_empty(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

async fn prune_execution_history(pool: PgPool) {
    let mut tick = tokio::time::interval(Duration::from_secs(15 * 60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if let Err(err) =
            wormation_db::workflow_state::prune_expired(&pool, retention::BATCH_SIZE).await
        {
            tracing::warn!(%err, "pruning expired workflow state failed");
        }
        loop {
            match retention::prune(&pool).await {
                Ok(Some(count)) if count == retention::BATCH_SIZE as u64 => {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                Ok(_) => break,
                Err(err) => {
                    tracing::warn!(%err, "pruning execution history failed");
                    break;
                }
            }
        }
        if let Err(err) = wormation_db::packages::prune_tests(&pool, 20).await {
            tracing::warn!(%err, "pruning expired package draft snapshots failed");
        }
    }
}

async fn metrics(State(state): State<AppState>) -> Response {
    match wormation_db::queue::depth(&state.pool).await {
        Ok(depth) => observability::metrics::render(&state.pool, Some(depth), false),
        Err(err) => {
            tracing::warn!(%err, "reading queue depth failed");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}
