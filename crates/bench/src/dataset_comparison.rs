use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Json};
use uuid::Uuid;

use crate::{rustmation::Rustmation, scenarios::Scenario};
use rustmation_bench::record_percentiles;

pub const DEFAULT_ROWS_PER_BUCKET: usize = 3_000;

pub fn input(rows: usize) -> Value {
    let left: Vec<_> = (0..3 * rows).map(|id| row(id, 1)).collect();
    let right: Vec<_> = (rows..4 * rows)
        .rev()
        .map(|id| row(id, right_version(id, rows)))
        .collect();
    json!({ "left": left, "right": right })
}

fn row(id: usize, version: u8) -> Value {
    json!({ "id": id, "version": version })
}

fn right_version(id: usize, rows: usize) -> u8 {
    if (2 * rows..3 * rows).contains(&id) {
        2
    } else {
        1
    }
}

fn expected(rows: usize) -> Value {
    let wrapped = |id, version| json!({"row": row(id, version)});
    let left_only: Vec<_> = (0..rows).map(|id| wrapped(id, 1)).collect();
    let equal: Vec<_> = (rows..2 * rows).map(|id| wrapped(id, 1)).collect();
    let changed: Vec<_> = (2 * rows..3 * rows)
        .map(|id| json!({"left": wrapped(id, 1), "right": wrapped(id, 2)}))
        .collect();
    let right_only: Vec<_> = (3 * rows..4 * rows)
        .rev()
        .map(|id| wrapped(id, 1))
        .collect();
    json!({ "leftOnly": left_only, "equal": equal, "changed": changed, "rightOnly": right_only })
}

pub async fn verify(
    db: &PgPool,
    api: &Rustmation,
    scenario: Scenario,
    runs: &[Uuid],
    rows: usize,
    measurements: &mut BTreeMap<String, f64>,
) -> Result<()> {
    let expected = expected(rows);
    let mut node_times = Vec::with_capacity(runs.len());
    for id in runs {
        let (Json(mut actual), ms): (Json<Value>, f64) = sqlx::query_as(
            "SELECT (SELECT jsonb_object_agg(o.port, o.items) FROM node_run_outputs o
                     WHERE o.tenant_id = n.tenant_id AND o.run_id = n.run_id AND o.node_id = n.node_id),
                    extract(epoch FROM n.finished_at - n.started_at)::float8 * 1000
             FROM node_runs n JOIN runs r ON r.tenant_id = n.tenant_id AND r.id = n.run_id
             WHERE n.tenant_id = $1 AND r.flow_id = $2 AND n.run_id = $3
               AND n.node_id = 'compare' AND n.status = 'succeeded'",
        )
        .bind(api.tenant)
        .bind(api.flow)
        .bind(id)
        .fetch_one(db)
        .await
        .with_context(|| format!("reading comparison outputs for run {id}"))?;

        if scenario == Scenario::CompareCode {
            let items = actual
                .get_mut("main")
                .and_then(Value::as_array_mut)
                .context("missing Code output")?;
            ensure!(
                items.len() == 1,
                "Code must return one object with four buckets"
            );
            actual = items.pop().expect("checked length");
        }
        ensure!(
            actual == expected,
            "{scenario:?} run {id}: comparison output differs from expected"
        );
        node_times.push(ms);
    }

    record_percentiles(measurements, "compare_checkpoint", &mut node_times);
    measurements.insert("snapshot_rows_per_side".into(), (3 * rows) as f64);
    measurements.insert("verified_rows_per_bucket".into(), rows as f64);
    measurements.insert("verified_runs".into(), runs.len() as f64);
    Ok(())
}
