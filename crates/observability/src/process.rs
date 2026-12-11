use std::time::Duration;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::{sync::watch, time::MissedTickBehavior};

#[derive(Clone, Copy)]
pub struct ProcessUsage {
    pub cpu_usage_percent: Option<f32>,
    pub resident_memory_bytes: u64,
}

/// Keep one recent sample for the current process, regardless of how many clients request it.
pub fn sample_usage() -> watch::Receiver<Option<ProcessUsage>> {
    let (writer, reader) = watch::channel(None);
    tokio::spawn(async move {
        let Ok(pid) = sysinfo::get_current_pid() else {
            return;
        };
        let mut system = System::new();
        let refresh = ProcessRefreshKind::nothing()
            .with_cpu()
            .with_memory()
            .without_tasks();
        let mut has_baseline = false;
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = writer.closed() => break,
                _ = tick.tick() => {}
            }
            let updated =
                system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, refresh);
            let usage = system
                .process(pid)
                .filter(|_| updated > 0)
                .map(|process| ProcessUsage {
                    // The first sample only establishes a CPU time baseline.
                    cpu_usage_percent: has_baseline
                        .then(|| process.cpu_usage())
                        .filter(|usage| usage.is_finite()),
                    resident_memory_bytes: process.memory(),
                });
            has_baseline = usage.is_some();
            writer.send_replace(usage);
        }
    });
    reader
}
