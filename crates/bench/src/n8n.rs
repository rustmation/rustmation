use std::{collections::BTreeMap, time::Instant};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{Run, scenarios::Scenario, write_result};

#[derive(Clone)]
pub struct Reference {
    url: String,
    pub flow: &'static str,
    scenario: Scenario,
}

impl Reference {
    pub fn new(url: &str, scenario: Scenario) -> Result<Self> {
        let flow = match scenario {
            Scenario::LatencySmall | Scenario::Throughput => "bench-latency",
            Scenario::FanoutItems => "bench-fanout",
            Scenario::BigData => "bench-big-data",
            Scenario::WaitHeavy => "bench-wait",
            Scenario::EditorPage => "bench-editor",
            Scenario::NativeSet | Scenario::WasmCode => {
                anyhow::bail!("this scenario compares two Rustmation nodes");
            }
        };
        Ok(Self {
            url: url.into(),
            flow,
            scenario,
        })
    }

    pub async fn trigger(&self, http: &reqwest::Client, input: &str) -> Result<()> {
        let response = http
            .post(format!("{}/webhook/{}", self.url, self.flow))
            .header("content-type", "application/json")
            .body(input.to_owned())
            .send()
            .await?
            .error_for_status()?;
        let value: Value = response.json().await?;
        if self.scenario.webhook() {
            ensure!(
                value["ok"] == true,
                "reference HTTP node did not return the mock response: {value}"
            );
        } else if self.scenario != Scenario::WaitHeavy {
            let first_id = if self.scenario == Scenario::FanoutItems {
                12
            } else {
                0
            };
            ensure!(
                value["id"] == first_id,
                "unexpected reference output: {value}"
            );
        }
        Ok(())
    }

    pub async fn totals(
        &self,
        db: &PgPool,
        cutoff: chrono::DateTime<chrono::Utc>,
        scenario: Scenario,
        metrics: &mut BTreeMap<String, f64>,
        errors: &mut Vec<String>,
    ) -> Result<Vec<f64>> {
        let rows: Vec<(String, Option<f64>)> = sqlx::query_as(
            r#"SELECT status, extract(epoch FROM "stoppedAt" - "createdAt")::float8 * 1000
               FROM execution_entity WHERE "workflowId" = $1 AND "createdAt" >= $2"#,
        )
        .bind(self.flow)
        .bind(cutoff)
        .fetch_all(db)
        .await?;
        let completed: Vec<_> = rows
            .iter()
            .filter_map(|(status, ms)| (*ms).filter(|_| status == "success"))
            .collect();
        let failures = rows
            .iter()
            .filter(|(status, _)| matches!(status.as_str(), "error" | "crashed" | "canceled"))
            .count();
        metrics.insert("succeeded_in_db".into(), completed.len() as f64);
        metrics.insert("failed_in_db".into(), failures as f64);
        if scenario == Scenario::WaitHeavy {
            metrics.insert(
                "pending_at_end".into(),
                (rows.len() - completed.len() - failures) as f64,
            );
            errors.extend(
                (0..failures)
                    .map(|_| "reference wait execution failed after acceptance".to_owned()),
            );
        } else if failures > errors.len() {
            errors.resize(failures, "reference execution failed".into());
        }
        if scenario.samples_rss() {
            let (value, logical): (i64, i64) = sqlx::query_as(
                r#"SELECT coalesce(sum(pg_column_size(d.data)), 0), coalesce(sum(octet_length(d.data)), 0)
                   FROM execution_data d JOIN execution_entity e ON e.id = d."executionId"
                   WHERE e."workflowId" = $1 AND e."createdAt" >= $2"#,
            ).bind(self.flow).bind(cutoff).fetch_one(db).await?;
            metrics.insert("db_payload_column_bytes".into(), value as f64);
            metrics.insert("db_payload_serialized_bytes".into(), logical as f64);
        }
        Ok(completed)
    }

    pub async fn editor(
        &self,
        http: &reqwest::Client,
        db: &PgPool,
        args: &Run,
        input: &str,
        count: usize,
        clients: usize,
    ) -> Result<()> {
        ensure!(
            clients == 1,
            "the reference editor scenario uses one client"
        );
        let email = &args.email;
        let password = "LocalBench42!";
        let setup = http.post(format!("{}/rest/owner/setup", self.url))
            .json(&json!({"email":email,"firstName":"Local","lastName":"Benchmark","password":password}))
            .send().await?;
        let login = if setup.status().is_success() {
            setup
        } else {
            http.post(format!("{}/rest/login", self.url))
                .json(&json!({"emailOrLdapLoginId":email,"password":password}))
                .send()
                .await?
                .error_for_status()?
        };
        let cookie = login
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|header| header.to_str().ok())
            .filter_map(|header| header.split(';').next())
            .find(|header| header.starts_with("n8n-auth="))
            .context("reference did not set an editor session cookie")?;

        self.trigger(http, input).await?;
        let execution: i32 = sqlx::query_scalar(
            r#"SELECT id FROM execution_entity WHERE "workflowId" = $1 AND status = 'success' ORDER BY id DESC LIMIT 1"#,
        ).bind(self.flow).fetch_one(db).await?;
        let mut errors = Vec::new();
        let mut samples = Vec::new();
        let mut bytes = 0;
        let started = Instant::now();
        for _ in 0..count {
            let start = Instant::now();
            let read = async {
                let response = http
                    .get(format!("{}/rest/executions/{execution}", self.url))
                    .header("cookie", cookie)
                    .send()
                    .await?
                    .error_for_status()?
                    .bytes()
                    .await?;
                let value: Value = serde_json::from_slice(&response)?;
                ensure!(
                    value["data"]["data"]
                        .as_str()
                        .is_some_and(|data| data.len() > input.len()),
                    "reference editor did not return the full saved execution"
                );
                Ok::<_, anyhow::Error>(response.len())
            };
            match read.await {
                Ok(size) => {
                    bytes = size;
                    samples.push(start.elapsed().as_secs_f64() * 1000.0);
                }
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
        let mut measurements = BTreeMap::from([
            ("wall_seconds".into(), started.elapsed().as_secs_f64()),
            ("full_execution_response_bytes".into(), bytes as f64),
            (
                "error_rate".into(),
                errors.len() as f64 / count.max(1) as f64,
            ),
        ]);
        rustmation_bench::record_percentiles(&mut measurements, "full_execution", &mut samples);
        write_result(args, clients, None, count, errors, measurements)
    }
}
