use std::collections::{BTreeMap, HashMap};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use wormation_db::{
    PgPool, RunStatus, Uuid, queue,
    runs::{RunRow, RunSummary},
    trace,
};
use wormation_engine::Node;

use crate::{Error, Result, runs};

#[derive(Clone, Copy, Serialize)]
pub struct Interval {
    pub start_ms: i64,
    pub end_ms: Option<i64>,
}

#[derive(Serialize)]
pub struct NodeTiming {
    pub node_id: String,
    pub name: String,
    pub kind: String,
    pub status: Option<&'static str>,
    pub reason: Option<&'static str>,
    pub attempts: i32,
    pub output_items: Option<i64>,
    pub elapsed: Option<Interval>,
    pub segments: Vec<Segment>,
    pub segments_truncated: bool,
}

#[derive(Serialize)]
pub struct Segment {
    pub sequence: i32,
    pub claim: i32,
    pub attempt: i32,
    pub phases: Vec<Phase>,
}

#[derive(Serialize)]
pub struct Phase {
    pub phase: String,
    pub interval: Interval,
    pub eligible_ms: Option<i64>,
}

#[derive(Serialize)]
pub struct Rank {
    pub node_id: String,
    pub name: String,
    pub duration_ms: i64,
    pub dominant_phase: String,
}

#[derive(Serialize)]
pub struct Page {
    pub elapsed_ms: i64,
    pub active: bool,
    pub queue: Interval,
    pub nodes: Vec<NodeTiming>,
    pub next_cursor: Option<String>,
    pub previous_cursor: Option<String>,
    pub slowest: Vec<Rank>,
    pub slowest_delays: Vec<Rank>,
    pub incomplete: bool,
    pub detailed: bool,
    pub truncated: bool,
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    run: Uuid,
    offset: usize,
    limit: usize,
}

impl Cursor {
    fn decode(run: Uuid, limit: usize, cursor: &str) -> Result<usize> {
        if cursor.is_empty() {
            return Ok(0);
        }
        let invalid = || Error::Invalid("invalid trace cursor for this run".into());
        if cursor.len() > 128 {
            return Err(invalid());
        }
        let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| invalid())?;
        let cursor: Self = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if cursor.run != run || cursor.limit != limit {
            return Err(invalid());
        }
        Ok(cursor.offset)
    }

    fn encode(run: Uuid, offset: usize, limit: usize) -> String {
        URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&Self { run, offset, limit }).expect("serializable cursor"))
    }
}

pub async fn list(
    pool: &PgPool,
    tenant: Uuid,
    id: Uuid,
    cursor: &str,
    limit: u32,
    focus: Option<&str>,
) -> Result<Page> {
    let run = runs::get(pool, tenant, id).await?;
    from_snapshot(pool, tenant, &run, cursor, limit, focus).await
}

async fn from_snapshot(
    pool: &PgPool,
    tenant: Uuid,
    run: &RunRow,
    cursor: &str,
    limit: u32,
    focus: Option<&str>,
) -> Result<Page> {
    let id = run.summary.id;
    let limit = if limit == 0 { 20 } else { limit.min(50) } as usize;
    let definition = &run.definition.0;
    let order = definition
        .execution_order()
        .unwrap_or_else(|_| definition.nodes.iter().collect());
    let offset = if let Some(node) = focus {
        if !cursor.is_empty() {
            return Err(Error::Invalid(
                "supply a trace cursor or a focused node".into(),
            ));
        }
        let index = order
            .iter()
            .position(|candidate| candidate.id == node)
            .ok_or(Error::NotFound("snapshot node"))?;
        index / limit * limit
    } else {
        Cursor::decode(id, limit, cursor)?
    };
    let states = queue::node_states(pool, tenant, id).await?;
    let states = states
        .iter()
        .map(|state| (state.node_id.as_str(), state))
        .collect::<HashMap<_, _>>();
    let path = run
        .stop_node
        .as_deref()
        .map(|target| definition.run_scope(target, run.stop_before_target));
    let end = run.summary.finished_at.unwrap_or_else(Utc::now);
    let elapsed_ms = (end - run.summary.created_at).num_milliseconds().max(0);
    let queue_end = run
        .summary
        .started_at
        .or(run.summary.finished_at)
        .and_then(|at| offset_at(&run.summary, end, at));
    let (detail, truncated) = if run.trace_detail {
        trace::read(pool, tenant, id).await?
    } else {
        Default::default()
    };
    let mut detail_by_node = HashMap::<_, Vec<_>>::new();
    for segment in detail {
        detail_by_node
            .entry(segment.node_id.clone())
            .or_default()
            .push(segment);
    }
    let mut ranked = Vec::new();
    let mut delays = Vec::new();
    let mut page = Vec::new();
    let mut incomplete = false;
    for (index, node) in order.iter().enumerate() {
        let state = states.get(node.id.as_str()).copied();
        let timing = state.and_then(|state| basic_interval(&run.summary, end, state));
        let reused = state.is_some_and(|state| state.reused_from.is_some());
        let records = detail_by_node.remove(&node.id).unwrap_or_default();
        let mut segments = Vec::with_capacity(records.len());
        for segment in records {
            let mut phases = Vec::new();
            for phase in segment.phases.0 {
                if let Some(phase) = detailed_phase(&run.summary, end, phase) {
                    incomplete |= phase.phase == "interrupted";
                    phases.push(phase);
                } else {
                    incomplete = true;
                }
            }
            segments.push(Segment {
                sequence: segment.sequence,
                claim: segment.claim,
                attempt: segment.attempt,
                phases,
            });
        }
        let measured = segments.iter().any(|segment| !segment.phases.is_empty());
        if measured {
            if let Some(rank) = rank(node, &segments, false) {
                ranked.push(rank);
            }
            if let Some(rank) = rank(node, &segments, true) {
                delays.push(rank);
            }
        } else if !reused
            && node.kind != "core.wait"
            && let Some(timing) = timing
            && let Some(finish) = timing.end_ms
        {
            ranked.push(Rank {
                node_id: node.id.clone(),
                name: label(node),
                duration_ms: finish - timing.start_ms,
                dominant_phase: "elapsed".into(),
            });
        }
        if state.is_some_and(|state| state.status != RunStatus::Skipped)
            && !reused
            && !measured
            && (run.trace_detail || timing.is_none())
        {
            incomplete = true;
        }
        if (offset..offset.saturating_add(limit)).contains(&index) {
            let outside = path
                .as_ref()
                .is_some_and(|path| !path.contains(node.id.as_str()));
            let reason = match state {
                None if outside => Some("outside_partial_run"),
                None if run.summary.breakpoint_node.as_deref() == Some(&node.id) => {
                    Some("breakpoint")
                }
                Some(_) if reused => Some("reused"),
                Some(_) if node.disabled => Some("disabled"),
                Some(state) if state.status == RunStatus::Skipped => Some("skipped"),
                Some(_) if !node.pin_data.is_empty() && run.summary.mode == "manual" => {
                    Some("pinned")
                }
                Some(state) if state.started_at < run.summary.created_at => Some("unmeasured"),
                Some(_) if timing.is_none() && !measured => Some("unmeasured"),
                _ => None,
            };
            const MAX_SEGMENTS_PER_NODE: usize = 16;
            let segments_truncated = segments.len() > MAX_SEGMENTS_PER_NODE;
            segments.truncate(MAX_SEGMENTS_PER_NODE);
            page.push(NodeTiming {
                node_id: node.id.clone(),
                name: label(node),
                kind: node.kind.clone(),
                status: state.map(|state| state.status.as_str()),
                reason,
                attempts: state.map_or(0, |state| state.attempts),
                output_items: state.map(|state| state.item_counts.0.values().sum()),
                elapsed: if reused || measured { None } else { timing },
                segments,
                segments_truncated,
            });
        }
    }
    let next = offset.saturating_add(limit);
    Ok(Page {
        elapsed_ms,
        active: !run.summary.status.is_final(),
        queue: Interval {
            start_ms: 0,
            end_ms: queue_end,
        },
        nodes: page,
        next_cursor: (next < order.len()).then(|| Cursor::encode(id, next, limit)),
        previous_cursor: (offset > 0)
            .then(|| Cursor::encode(id, offset.saturating_sub(limit), limit)),
        slowest: top(ranked),
        slowest_delays: top(delays),
        incomplete,
        detailed: run.trace_detail,
        truncated,
    })
}

fn top(mut ranking: Vec<Rank>) -> Vec<Rank> {
    ranking.sort_unstable_by(|left, right| {
        right
            .duration_ms
            .cmp(&left.duration_ms)
            .then_with(|| left.node_id.cmp(&right.node_id))
    });
    ranking.truncate(5);
    ranking
}

fn rank(node: &Node, segments: &[Segment], delays: bool) -> Option<Rank> {
    let mut totals: BTreeMap<&str, i64> = BTreeMap::new();
    for phase in segments.iter().flat_map(|segment| &segment.phases) {
        let delay = matches!(
            phase.phase.as_str(),
            "ready" | "retry" | "wait" | "child_run" | "breakpoint"
        );
        if delay == delays
            && let Some(end_ms) = phase.interval.end_ms
        {
            *totals.entry(&phase.phase).or_default() += end_ms - phase.interval.start_ms;
        }
    }
    let dominant = totals.iter().max_by_key(|(_, duration)| *duration)?.0;
    Some(Rank {
        node_id: node.id.clone(),
        name: label(node),
        duration_ms: totals.values().sum(),
        dominant_phase: (*dominant).into(),
    })
}

fn detailed_phase(run: &RunSummary, end: DateTime<Utc>, timing: trace::Phase) -> Option<Phase> {
    let start_ms = offset_at(run, end, timing.start_at)?;
    let end_ms = match timing.end_at {
        Some(finished) if finished >= timing.start_at => Some(offset_at(run, end, finished)?),
        None if timing.phase == "interrupted" || !run.status.is_final() => None,
        _ => return None,
    };
    let eligible_ms = timing
        .eligible_at
        .map(|at| (at - run.created_at).num_milliseconds().max(0));
    Some(Phase {
        phase: timing.phase,
        interval: Interval { start_ms, end_ms },
        eligible_ms,
    })
}

fn label(node: &Node) -> String {
    if node.name.trim().is_empty() {
        node.kind.clone()
    } else {
        node.name.chars().take(200).collect()
    }
}

fn offset_at(run: &RunSummary, end: DateTime<Utc>, time: DateTime<Utc>) -> Option<i64> {
    (time >= run.created_at && time <= end).then(|| (time - run.created_at).num_milliseconds())
}

fn basic_interval(
    run: &RunSummary,
    end: DateTime<Utc>,
    state: &queue::NodeState,
) -> Option<Interval> {
    let claimed = run.started_at?;
    if run.attempts != 1
        || state.attempts != 1
        || state.started_at < claimed
        || state.status == RunStatus::Cancelled
    {
        return None;
    }
    let start_ms = offset_at(run, end, state.started_at)?;
    let end_ms = match state.finished_at {
        Some(finished) if finished >= state.started_at => Some(offset_at(run, end, finished)?),
        None if !run.status.is_final() && state.status == RunStatus::Running => None,
        _ => return None,
    };
    Some(Interval { start_ms, end_ms })
}
