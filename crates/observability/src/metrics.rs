use std::sync::LazyLock;

use axum::{
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use prometheus::{
    Encoder, Histogram, HistogramVec, IntCounterVec, IntGauge, TextEncoder, exponential_buckets,
    register_histogram, register_histogram_vec, register_int_counter_vec, register_int_gauge,
};
use sqlx::PgPool;

static RUNS: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "rustmation_runs_total",
        "Terminal run transitions",
        &["status"]
    )
    .unwrap()
});
static RUN_DURATION: LazyLock<Histogram> = LazyLock::new(|| {
    register_histogram!(
        "rustmation_run_duration_seconds",
        "Run creation to terminal state, including waits",
        exponential_buckets(0.001, 2.0, 20).unwrap()
    )
    .unwrap()
});
static QUEUE_WAIT: LazyLock<Histogram> = LazyLock::new(|| {
    register_histogram!(
        "rustmation_queue_wait_seconds",
        "Time between becoming eligible and being claimed, per attempt",
        exponential_buckets(0.001, 2.0, 20).unwrap()
    )
    .unwrap()
});
static NODE_DURATION: LazyLock<HistogramVec> = LazyLock::new(|| {
    register_histogram_vec!(
        "rustmation_node_duration_seconds",
        "Node execution attempt including input and output IO",
        &["type"],
        exponential_buckets(0.001, 2.0, 17).unwrap()
    )
    .unwrap()
});
static NODE_BYTES: LazyLock<Histogram> = LazyLock::new(|| {
    register_histogram!(
        "rustmation_node_output_bytes",
        "Serialized bytes persisted per successful node attempt",
        exponential_buckets(16.0, 4.0, 12).unwrap()
    )
    .unwrap()
});
static ACTIVE: LazyLock<IntGauge> = LazyLock::new(|| {
    register_int_gauge!(
        "rustmation_worker_active_runs",
        "Run attempts occupying worker slots"
    )
    .unwrap()
});
static AI_TOKENS: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "rustmation_ai_tokens_total",
        "Model token usage reported by providers",
        &["direction"]
    )
    .unwrap()
});

pub fn ai_usage(input: u64, output: u64) {
    AI_TOKENS.with_label_values(&["input"]).inc_by(input);
    AI_TOKENS.with_label_values(&["output"]).inc_by(output);
}

pub fn run_finished(status: &str, seconds: f64) {
    RUNS.with_label_values(&[status]).inc();
    RUN_DURATION.observe(seconds.max(0.0));
}

pub fn queue_wait(seconds: f64) {
    QUEUE_WAIT.observe(seconds.max(0.0));
}

pub fn node_timer(kind: &str) -> prometheus::HistogramTimer {
    NODE_DURATION.with_label_values(&[kind]).start_timer()
}

pub fn node_output(bytes: usize) {
    NODE_BYTES.observe(bytes as f64);
}

pub fn occupy_slot() -> Slot {
    ACTIVE.inc();
    Slot { _private: () }
}

pub struct Slot {
    _private: (),
}

impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE.dec();
    }
}

/// Queue depth is reported only by API servers. It is shared state; use
/// max across server replicas, and sum worker slots across worker replicas.
pub fn render(pool: &PgPool, queue_depth: Option<i64>, worker: bool) -> Response {
    for status in ["succeeded", "failed", "cancelled"] {
        RUNS.with_label_values(&[status]);
    }
    LazyLock::force(&RUN_DURATION);
    LazyLock::force(&QUEUE_WAIT);
    LazyLock::force(&NODE_BYTES);
    if worker {
        LazyLock::force(&ACTIVE);
    }
    let encoder = TextEncoder::new();
    let Ok(mut body) = encoder.encode_to_string(&prometheus::gather()) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    use std::fmt::Write as _;
    for (name, value) in [
        ("size", i64::from(pool.size())),
        ("idle", pool.num_idle() as i64),
        ("max", i64::from(pool.options().get_max_connections())),
    ] {
        let _ = writeln!(
            body,
            "# TYPE rustmation_db_pool_{name} gauge\nrustmation_db_pool_{name} {value}"
        );
    }
    if let Some(depth) = queue_depth {
        let _ = writeln!(
            body,
            "# TYPE rustmation_queue_depth gauge\nrustmation_queue_depth {depth}"
        );
    }
    (
        [(header::CONTENT_TYPE, encoder.format_type().to_owned())],
        body,
    )
        .into_response()
}
