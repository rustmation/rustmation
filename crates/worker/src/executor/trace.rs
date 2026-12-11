use chrono::{DateTime, TimeDelta, Utc};
use rustmation_db::{
    queue::NodeState,
    trace::{Checkpoint, Phase},
};
use std::time::Instant;

use super::Execution;

/// Use the DB claim time as the wall-clock anchor for this worker's durations.
pub(super) struct Clock {
    wall: DateTime<Utc>,
    tick: Instant,
}

impl Clock {
    pub(super) fn new(wall: DateTime<Utc>) -> Self {
        Self {
            wall,
            tick: Instant::now(),
        }
    }

    fn at(&self, tick: Instant) -> DateTime<Utc> {
        self.wall
            + TimeDelta::from_std(tick.saturating_duration_since(self.tick)).unwrap_or_default()
    }
}

pub(super) struct Capture<'a> {
    clock: Option<&'a Clock>,
    attempt: i32,
    phases: Vec<Phase>,
}

impl<'a> Capture<'a> {
    pub(super) fn new(clock: Option<&'a Clock>, previous: Option<&NodeState>) -> Self {
        Self {
            clock,
            attempt: previous.map_or(0, |state| state.attempts),
            phases: Vec::new(),
        }
    }

    pub(super) fn begin(&self) -> Option<Instant> {
        self.clock.map(|_| Instant::now())
    }

    pub(super) fn end(&mut self, phase: &'static str, start: Option<Instant>) {
        if let (Some(clock), Some(start)) = (self.clock, start) {
            self.phases.push(Phase {
                phase: phase.into(),
                start_at: clock.at(start),
                end_at: Some(clock.at(Instant::now())),
                eligible_at: None,
            });
        }
    }

    pub(super) fn set_attempt(&mut self, attempt: i32) {
        self.attempt = attempt;
    }

    pub(super) fn checkpoint(&self, output_start: Option<Instant>) -> Option<Checkpoint<'_>> {
        let clock = self.clock?;
        Some(Checkpoint {
            attempt: self.attempt,
            phases: &self.phases,
            output_start: clock.at(output_start?),
            sent_at: clock.at(Instant::now()),
        })
    }

    pub(super) fn clear(&mut self) {
        self.phases.clear();
    }

    pub(super) fn interrupt(&mut self, start: Option<Instant>) {
        if let (Some(clock), Some(start)) = (self.clock, start) {
            self.interrupted_attempt(clock.at(start));
        }
    }

    pub(super) fn interrupted_attempt(&mut self, start_at: DateTime<Utc>) {
        if self.clock.is_some() {
            self.phases.push(Phase {
                phase: "interrupted".into(),
                start_at,
                end_at: None,
                eligible_at: None,
            });
        }
    }

    pub(super) async fn flush(&mut self, run: &Execution<'_>, node: &str) {
        if self.phases.is_empty() {
            return;
        }
        let result = rustmation_db::trace::append(
            run.pool,
            run.tenant,
            run.claim,
            node,
            self.attempt,
            &self.phases,
        )
        .await;
        self.phases.clear();
        if let Err(error) = result {
            tracing::warn!(%error, run_id = %run.claim.id, node, "run trace segment could not be recorded");
        }
    }
}
