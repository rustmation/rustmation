use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use sqlx::PgPool;
use tokio::{
    process::Command,
    sync::oneshot,
    task::{JoinHandle, JoinSet},
};
use uuid::Uuid;

use crate::{Run, Target, rustmation::Rustmation, scenarios::Scenario};

pub struct Monitor {
    stop: oneshot::Sender<()>,
    settled: Arc<AtomicBool>,
    task: JoinHandle<Result<BTreeMap<String, f64>>>,
}

impl Monitor {
    pub fn start(
        args: &Run,
        target: &Target,
        db: &PgPool,
        http: &reqwest::Client,
        cutoff: chrono::DateTime<chrono::Utc>,
    ) -> Self {
        let (stop, mut end) = oneshot::channel();
        let (args, target, db, http) = (args.clone(), target.clone(), db.clone(), http.clone());
        let settled = Arc::new(AtomicBool::new(false));
        let after_burst = settled.clone();
        let task = tokio::spawn(async move {
            let mut stats = BTreeMap::new();
            let (mut slot_sum, mut slot_samples) = (0.0, 0.0);
            let scenario = args.scenario;
            if !scenario.samples_rss()
                && !matches!(scenario, Scenario::Throughput | Scenario::WaitHeavy)
            {
                return Ok(stats);
            }
            let interval = if scenario.samples_rss() { 35 } else { 200 };
            let mut tick = tokio::time::interval(Duration::from_millis(interval));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut samples = 0;
            loop {
                tokio::select! {
                    biased;
                    _ = &mut end => break,
                    _ = tick.tick() => {}
                }
                if scenario.samples_rss() && !args.worker_containers.is_empty() {
                    let active_nodes = match &target {
                        Target::Rust(api) => Some(rust_active_nodes(&db, api).await?),
                        Target::N8n(_) => None,
                    };
                    let rss = sample_rss(&args.worker_containers, matches!(target, Target::N8n(_)))
                        .await?;
                    peak(
                        &mut stats,
                        "worker_rss_peak_bytes",
                        rss.values().copied().fold(0.0, f64::max),
                    );
                    peak(
                        &mut stats,
                        "workers_combined_rss_peak_bytes",
                        rss.values().sum(),
                    );
                    if let Some(nodes) = active_nodes {
                        for (worker, node) in nodes {
                            if let Some(bytes) = rss.get(&worker) {
                                peak(
                                    &mut stats,
                                    &format!("worker_rss_node_{node}_peak_bytes"),
                                    *bytes,
                                );
                            }
                        }
                    }
                } else if matches!(scenario, Scenario::Throughput | Scenario::WaitHeavy) {
                    let metrics = scrape(&http, &format!("{}/metrics", args.url)).await?;
                    let (depth, slots) = match &target {
                        Target::Rust(_) => (
                            read_gauge(&metrics, "rustmation_queue_depth")?,
                            if scenario == Scenario::WaitHeavy {
                                worker_slots(&http, &args.worker_metrics).await?
                            } else {
                                None
                            },
                        ),
                        Target::N8n(_) => (
                            read_gauge(&metrics, "n8n_scaling_mode_queue_jobs_waiting")?,
                            Some(read_gauge(&metrics, "n8n_scaling_mode_queue_jobs_active")?),
                        ),
                    };
                    peak(&mut stats, "queue_depth_peak", depth);
                    if scenario == Scenario::WaitHeavy {
                        let parked = match &target {
                            Target::Rust(api) => sqlx::query_scalar(
                                "SELECT count(*) FROM runs WHERE tenant_id = $1 AND flow_id = $2 AND status = 'waiting'",
                            ).bind(api.tenant).bind(api.flow).fetch_one(&db).await?,
                            Target::N8n(reference) => sqlx::query_scalar::<_, i64>(
                                r#"SELECT count(*) FROM execution_entity
                                   WHERE "workflowId" = $1 AND "createdAt" >= $2 AND status = 'waiting'"#,
                            ).bind(reference.flow).bind(cutoff).fetch_one(&db).await?,
                        };
                        peak(&mut stats, "parked_runs_peak", parked as f64);
                        if let Some(slots) = slots {
                            peak(&mut stats, "worker_slots_peak", slots);
                            if after_burst.load(Ordering::Relaxed) {
                                slot_sum += slots;
                                slot_samples += 1.0;
                            }
                        }
                    }
                }
                samples += 1;
            }
            if slot_samples > 0.0 {
                stats.insert(
                    "worker_slots_post_burst_mean".into(),
                    slot_sum / slot_samples,
                );
            }
            stats.insert("resource_samples".into(), samples as f64);
            Ok(stats)
        });
        Self {
            stop,
            settled,
            task,
        }
    }

    pub fn burst_accepted(&self) {
        self.settled.store(true, Ordering::Relaxed);
    }

    pub async fn finish(self) -> Result<BTreeMap<String, f64>> {
        let _ = self.stop.send(());
        self.task.await?
    }
}

fn peak(stats: &mut BTreeMap<String, f64>, name: &str, value: f64) {
    let metric = stats.entry(name.into()).or_insert(value);
    *metric = metric.max(value);
}

async fn scrape(http: &reqwest::Client, url: &str) -> Result<String> {
    Ok(http
        .get(url)
        .timeout(Duration::from_secs(5))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?)
}

fn read_gauge(body: &str, name: &str) -> Result<f64> {
    body.lines()
        .find_map(|line| line.split_once(' ').filter(|(key, _)| *key == name))
        .with_context(|| format!("metrics endpoint did not expose {name}"))?
        .1
        .trim()
        .parse()
        .with_context(|| format!("invalid {name} gauge"))
}

async fn worker_slots(http: &reqwest::Client, urls: &[String]) -> Result<Option<f64>> {
    if urls.is_empty() {
        return Ok(None);
    }
    let mut total = 0.0;
    for url in urls {
        total += read_gauge(&scrape(http, url).await?, "rustmation_worker_active_runs")?;
    }
    Ok(Some(total))
}

async fn sample_rss(ids: &[String], n8n: bool) -> Result<BTreeMap<String, f64>> {
    let mut tasks = JoinSet::new();
    for id in ids {
        let id = id.clone();
        tasks.spawn(async move {
            let process = if n8n {
                // Tini is PID 1; select the Node worker rather than the init process.
                r#"set -- $(cat /proc/1/task/1/children); pid=$1; while [ "$(cat "/proc/$pid/comm")" != "node" ]; do set -- $(cat "/proc/$pid/task/$pid/children"); [ -n "$1" ] || exit 1; pid=$1; done; awk '/^VmRSS:/ { print $2 }' "/proc/$pid/status""#
            } else {
                "awk '/^VmRSS:/ { print $2 }' /proc/1/status"
            };
            let output = Command::new("docker").args(["exec", &id, "sh", "-ec", process])
                .kill_on_drop(true).output().await?;
            ensure!(output.status.success(), "reading RSS for {id}: {}", String::from_utf8_lossy(&output.stderr));
            let kib: f64 = std::str::from_utf8(&output.stdout)?.trim().parse()
                .with_context(|| format!("reading VmRSS for {id}"))?;
            // Docker's default hostname is the first 12 characters of its container ID.
            Ok::<_, anyhow::Error>((id.chars().take(12).collect(), kib * 1024.0))
        });
    }
    let mut samples = BTreeMap::new();
    while let Some(sample) = tasks.join_next().await {
        let (id, value) = sample??;
        samples.insert(id, value);
    }
    Ok(samples)
}

async fn rust_active_nodes(db: &PgPool, api: &Rustmation) -> Result<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT r.worker_id, n.node_id FROM node_runs n JOIN runs r ON r.tenant_id = n.tenant_id AND r.id = n.run_id
         WHERE r.tenant_id = $1 AND r.flow_id = $2 AND r.status = 'running' AND n.status = 'running'",
    ).bind(api.tenant).bind(api.flow).fetch_all(db).await?)
}

pub async fn rust_totals(
    db: &PgPool,
    api: &Rustmation,
    scenario: Scenario,
    ids: &[Uuid],
    metrics: &mut BTreeMap<String, f64>,
) -> Result<()> {
    if scenario == Scenario::WaitHeavy {
        let (succeeded, failed, pending): (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE status = 'succeeded'),
                    count(*) FILTER (WHERE status IN ('failed', 'cancelled')),
                    count(*) FILTER (WHERE finished_at IS NULL)
             FROM runs WHERE tenant_id = $1 AND flow_id = $2 AND id = ANY($3)",
        )
        .bind(api.tenant)
        .bind(api.flow)
        .bind(ids)
        .fetch_one(db)
        .await?;
        metrics.insert("succeeded_in_db".into(), succeeded as f64);
        metrics.insert("pending_at_end".into(), pending as f64);
        ensure!(
            failed == 0,
            "{failed} parked Rustmation runs failed after acceptance"
        );
        return Ok(());
    }
    let (node, items) = match scenario {
        Scenario::LatencySmall | Scenario::Throughput => ("http", 1),
        Scenario::FanoutItems => ("merge-b", 9_990),
        Scenario::NativeSet | Scenario::WasmCode => ("transform", 1),
        Scenario::BigData => ("pass-9", 100_000),
        _ => return Ok(()),
    };
    let valid: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node_runs n JOIN runs r ON r.tenant_id = n.tenant_id AND r.id = n.run_id
         WHERE r.tenant_id = $1 AND r.flow_id = $2 AND r.id = ANY($3)
           AND n.node_id = $4 AND n.status = 'succeeded' AND (n.item_counts->>'main')::integer = $5",
    )
    .bind(api.tenant)
    .bind(api.flow)
    .bind(ids)
    .bind(node)
    .bind(items)
    .fetch_one(db)
    .await?;
    ensure!(
        valid == ids.len() as i64,
        "{node}: {valid}/{} successful runs produced {items} expected items",
        ids.len()
    );
    metrics.insert("succeeded_in_db".into(), valid as f64);
    if scenario.samples_rss() || scenario.webhook() {
        let (stored, serialized): (i64, i64) = sqlx::query_as(
            "SELECT coalesce(sum(pg_column_size(o.items)), 0), coalesce(sum(o.size_bytes), 0)
             FROM node_run_outputs o JOIN runs r ON r.tenant_id = o.tenant_id AND r.id = o.run_id
             WHERE r.tenant_id = $1 AND r.flow_id = $2 AND r.id = ANY($3)",
        )
        .bind(api.tenant)
        .bind(api.flow)
        .bind(ids)
        .fetch_one(db)
        .await?;
        metrics.insert("db_payload_column_bytes".into(), stored as f64);
        metrics.insert("db_payload_serialized_bytes".into(), serialized as f64);
    }
    Ok(())
}
