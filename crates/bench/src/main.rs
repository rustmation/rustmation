mod n8n;
mod observe;
mod rustmation;
mod scenarios;

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use rustmation_bench::{ResultFile, compare, record_percentiles};
use sqlx::postgres::PgPoolOptions;
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::{rustmation::Rustmation, scenarios::Scenario};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Run(Box<Run>),
    Compare { a: PathBuf, b: PathBuf },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Engine {
    Rustmation,
    N8n,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum StoragePolicy {
    Full,
    OnError,
    None,
}

#[derive(Args, Clone)]
struct Run {
    #[arg(value_enum)]
    scenario: Scenario,
    #[arg(long, default_value = "rustmation")]
    engine: Engine,
    /// Storage policy for triggered Rustmation runs. Manual runs always keep data.
    #[arg(long, default_value = "full")]
    data_policy: StoragePolicy,
    #[arg(long, env = "BENCH_URL")]
    url: String,
    #[arg(long, env = "BENCH_DATABASE_URL", hide_env_values = true)]
    database_url: String,
    #[arg(long, env = "BENCH_EMAIL", default_value = "bench@example.invalid")]
    email: String,
    #[arg(
        long,
        env = "BENCH_PASSWORD",
        default_value = "local-bench-password",
        hide_env_values = true
    )]
    password: String,
    #[arg(long, env = "BENCH_MOCK_URL", default_value = "http://mock:8080/")]
    mock_url: String,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    runs: Option<u64>,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=2000))]
    clients: Option<u64>,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    seconds: Option<u64>,
    #[arg(long, env = "BENCH_WORKER_CONTAINERS", value_delimiter = ',')]
    worker_containers: Vec<String>,
    #[arg(long, env = "BENCH_WORKER_METRICS", value_delimiter = ',')]
    worker_metrics: Vec<String>,
    #[arg(long, env = "BENCH_ENGINE_VERSION")]
    engine_version: Option<String>,
    #[arg(long)]
    output: Option<PathBuf>,
    /// Fail if any measured operation failed (used by CI).
    #[arg(long)]
    require_success: bool,
}

#[derive(Default)]
struct Sample {
    run: Option<Uuid>,
    server_ms: Option<f64>,
}

#[derive(Clone)]
enum Target {
    Rust(Rustmation),
    N8n(n8n::Reference),
}

impl Target {
    async fn operation(
        &self,
        http: &reqwest::Client,
        args: &Run,
        input: &str,
        page: Option<Uuid>,
    ) -> Result<Sample> {
        match self {
            Self::Rust(api) => {
                if let Some(page) = page {
                    api.page(page, args.scenario).await?;
                    return Ok(Sample::default());
                }
                let id = api.trigger(http, input).await?;
                let server_ms = if args.scenario == Scenario::WaitHeavy {
                    None
                } else {
                    Some(api.completion(id).await?)
                };
                Ok(Sample {
                    run: Some(id),
                    server_ms,
                })
            }
            Self::N8n(reference) => {
                reference.trigger(http, input).await?;
                Ok(Sample::default())
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Run(args) => run(*args).await,
        Command::Compare { a, b } => {
            let a = read_result(a)?;
            let b = read_result(b)?;
            ensure!(
                a.scenario == b.scenario,
                "benchmarks use different scenarios"
            );
            println!(
                "A: {} {} ({} clients); B: {} {} ({} clients)\n",
                a.engine, a.engine_version, a.clients, b.engine, b.engine_version, b.clients
            );
            print!("{}", compare(&a.measurements, &b.measurements));
            Ok(())
        }
    }
}

fn read_result(path: PathBuf) -> Result<ResultFile> {
    serde_json::from_slice(
        &std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?,
    )
    .with_context(|| format!("decoding {}", path.display()))
}

async fn run(args: Run) -> Result<()> {
    let scenario = args.scenario;
    ensure!(
        args.data_policy == StoragePolicy::Full
            || (args.engine == Engine::Rustmation && scenario.webhook()),
        "non-full data policies can only be measured on triggered Rustmation workflows"
    );
    let clients = args.clients.map(|n| n as usize).unwrap_or(match scenario {
        Scenario::Throughput => 100,
        Scenario::WaitHeavy => 1_000,
        _ => 1,
    });
    ensure!(
        scenario == Scenario::Throughput || args.seconds.is_none(),
        "--seconds requires throughput"
    );
    ensure!(
        scenario != Scenario::Throughput || args.runs.is_none(),
        "throughput uses --seconds instead of --runs"
    );
    let timer =
        (scenario == Scenario::Throughput).then(|| Duration::from_secs(args.seconds.unwrap_or(60)));
    let count = args.runs.map(|n| n as usize).unwrap_or(scenario.runs());
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()?;
    let db = PgPoolOptions::new()
        .max_connections(4)
        .connect(&args.database_url)
        .await?;
    let target = match args.engine {
        Engine::Rustmation => Target::Rust(Rustmation::setup(&args, db.clone()).await?),
        Engine::N8n => Target::N8n(n8n::Reference::new(&args.url, scenario)?),
    };
    let items = scenario.input();
    let input: Arc<str> = match (&target, items) {
        (Target::N8n(_), serde_json::Value::Array(items)) => serde_json::json!({"items":items}),
        (_, value) => value,
    }
    .to_string()
    .into();

    // Prime the transport and both queues with the same small-flow warmup.
    if scenario.webhook() {
        for _ in 0..10 {
            tokio::time::timeout(
                Duration::from_secs(30),
                target.operation(&http, &args, &input, None),
            )
            .await
            .context("warming up small flow")??;
        }
    }
    let mut measurements = BTreeMap::new();
    let mut errors = Vec::new();
    let page = if scenario == Scenario::EditorPage {
        match &target {
            Target::Rust(api) => {
                let fixture = api.trigger(&http, &input).await?;
                tokio::time::timeout(Duration::from_secs(90), api.completion(fixture)).await??;
                Some(fixture)
            }
            Target::N8n(reference) => {
                return reference
                    .editor(&http, &db, &args, &input, count, clients)
                    .await;
            }
        }
    } else {
        None
    };

    let cutoff: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT date_trunc('milliseconds', clock_timestamp())")
            .fetch_one(&db)
            .await?;
    let wal_start: String = sqlx::query_scalar("SELECT pg_current_wal_insert_lsn()::text")
        .fetch_one(&db)
        .await?;
    let monitor = observe::Monitor::start(&args, &target, &db, &http, cutoff);
    let start = Instant::now();
    let deadline = timer.map(|d| start + d);
    let mut jobs = JoinSet::new();
    let mut attempted = 0;
    let mut successful_in_window = 0;
    let mut run_ids = Vec::new();
    let mut client_ms = Vec::new();
    let mut server_ms = Vec::new();
    loop {
        while jobs.len() < clients && deadline.map_or(attempted < count, |d| Instant::now() < d) {
            attempted += 1;
            let (target, http, args, input) =
                (target.clone(), http.clone(), args.clone(), input.clone());
            jobs.spawn(async move {
                let start = Instant::now();
                let result = tokio::time::timeout(
                    Duration::from_secs(180),
                    target.operation(&http, &args, &input, page),
                )
                .await
                .context("operation timed out")
                .and_then(|result| result);
                (
                    start.elapsed().as_secs_f64() * 1000.0,
                    Instant::now(),
                    result,
                )
            });
        }
        let Some(job) = jobs.join_next().await else {
            break;
        };
        let (ms, finished, result) = job?;
        match result {
            Ok(sample) => {
                if deadline.is_none_or(|d| finished <= d) {
                    successful_in_window += 1;
                }
                client_ms.push(ms);
                run_ids.extend(sample.run);
                server_ms.extend(sample.server_ms);
            }
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    if scenario == Scenario::WaitHeavy {
        // Both platforms accepted the burst. Measure the next full wait
        // interval, including jobs still queued or parked at its end.
        measurements.insert("accept_wall_seconds".into(), start.elapsed().as_secs_f64());
        monitor.burst_accepted();
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
    measurements.extend(monitor.finish().await?);
    measurements.insert("wall_seconds".into(), start.elapsed().as_secs_f64());
    let wal_bytes: f64 = sqlx::query_scalar(
        "SELECT pg_wal_lsn_diff(pg_current_wal_insert_lsn(), $1::text::pg_lsn)::float8",
    )
    .bind(wal_start)
    .fetch_one(&db)
    .await?;
    measurements.insert("db_wal_bytes".into(), wal_bytes);
    measurements.insert(
        "error_rate".into(),
        errors.len() as f64 / attempted.max(1) as f64,
    );
    if let Some(duration) = timer {
        measurements.insert(
            "runs_per_second".into(),
            successful_in_window as f64 / duration.as_secs_f64(),
        );
        measurements.insert("completed_in_window".into(), successful_in_window as f64);
    }
    if page.is_some() {
        record_percentiles(&mut measurements, "first_page", &mut client_ms);
    } else {
        let metric = if scenario == Scenario::WaitHeavy {
            "client_accept"
        } else {
            "client_completion"
        };
        record_percentiles(&mut measurements, metric, &mut client_ms);
        match &target {
            Target::Rust(api) => {
                observe::rust_totals(&db, api, scenario, &run_ids, &mut measurements).await?
            }
            Target::N8n(reference) => {
                server_ms = reference
                    .totals(&db, cutoff, scenario, &mut measurements, &mut errors)
                    .await?;
            }
        }
        record_percentiles(&mut measurements, "engine_completion", &mut server_ms);
        measurements.insert(
            "error_rate".into(),
            errors.len() as f64 / attempted.max(1) as f64,
        );
    }
    write_result(&args, clients, timer, attempted, errors, measurements)
}

fn write_result(
    args: &Run,
    clients: usize,
    duration: Option<Duration>,
    attempted: usize,
    errors: Vec<String>,
    measurements: BTreeMap<String, f64>,
) -> Result<()> {
    let engine = match args.engine {
        Engine::Rustmation => "rustmation",
        Engine::N8n => "n8n",
    };
    let result = ResultFile {
        schema_version: 1,
        engine: engine.into(),
        engine_version: args.engine_version.clone().unwrap_or_else(|| {
            if args.engine == Engine::Rustmation {
                env!("CARGO_PKG_VERSION").into()
            } else {
                "unknown".into()
            }
        }),
        scenario: args.scenario.id().into(),
        git_sha: command("git", &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into()),
        git_dirty: command("git", &["status", "--porcelain"]).is_some_and(|s| !s.is_empty()),
        machine: std::env::var("BENCH_MACHINE")
            .unwrap_or_else(|_| format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
        recorded_at: chrono::Utc::now().to_rfc3339(),
        topology: std::env::var("BENCH_TOPOLOGY").ok(),
        data_policy: args
            .data_policy
            .to_possible_value()
            .map(|value| value.get_name().to_owned()),
        clients,
        load_seconds: duration.as_ref().map(Duration::as_secs),
        attempted,
        errors,
        measurements,
    };
    println!(
        "## {} — {} ({} clients, {} attempted, {} errors)\n",
        result.engine,
        result.scenario,
        result.clients,
        result.attempted,
        result.errors.len()
    );
    println!("| Metric | Value |\n|---|---:|");
    for (name, value) in &result.measurements {
        println!("| {name} | {value:.3} |");
    }
    if let Some(path) = &args.output {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&result)? + "\n")?;
    }
    if let Some(error) = result.errors.first() {
        eprintln!("First error: {error}");
    }
    ensure!(
        !args.require_success || (result.errors.is_empty() && attempted > 0),
        "{} benchmark operation(s) failed",
        result.errors.len()
    );
    Ok(())
}

fn command(program: &str, args: &[&str]) -> Option<String> {
    let result = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}
