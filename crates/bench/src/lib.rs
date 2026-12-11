use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct ResultFile {
    pub schema_version: u32,
    pub engine: String,
    pub engine_version: String,
    pub scenario: String,
    pub git_sha: String,
    pub git_dirty: bool,
    pub machine: String,
    pub recorded_at: String,
    #[serde(default)]
    pub topology: Option<String>,
    #[serde(default)]
    pub data_policy: Option<String>,
    #[serde(default)]
    pub parallel_nodes: bool,
    pub clients: usize,
    pub load_seconds: Option<u64>,
    pub attempted: usize,
    pub errors: Vec<String>,
    pub measurements: BTreeMap<String, f64>,
}

/// Nearest rank: at least `percent` percent of observations are at or below
/// the reported value. Returns no value for an empty sample.
pub fn percentile(sorted: &[f64], percent: usize) -> Option<f64> {
    assert!((1..=100).contains(&percent));
    if sorted.is_empty() {
        return None;
    }
    sorted
        .get((sorted.len() * percent).div_ceil(100) - 1)
        .copied()
}

pub fn record_percentiles(out: &mut BTreeMap<String, f64>, name: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    for p in [50, 95, 99] {
        if let Some(value) = percentile(values, p) {
            out.insert(format!("{name}_p{p}_ms"), value);
        }
    }
}

pub fn compare(a: &BTreeMap<String, f64>, b: &BTreeMap<String, f64>) -> String {
    use std::{collections::BTreeSet, fmt::Write as _};

    let mut table = String::from("| Metric | A | B | Change (B vs A) |\n|---|---:|---:|---:|\n");
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let (before, after) = (a.get(key), b.get(key));
        let change = match (before, after) {
            (Some(before), Some(after)) if *before != 0.0 => {
                format!("{:+.1}%", (after / before - 1.0) * 100.0)
            }
            _ => "—".into(),
        };
        let render = |n: Option<&f64>| n.map_or("—".into(), |n| format!("{n:.3}"));
        let _ = writeln!(
            table,
            "| {key} | {} | {} | {change} |",
            render(before),
            render(after)
        );
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_handles_empty_single_and_small_samples() {
        assert_eq!(percentile(&[], 95), None);
        assert_eq!(percentile(&[8.0], 99), Some(8.0));
        assert_eq!(percentile(&[1.0, 2.0, 3.0, 4.0], 50), Some(2.0));
        assert_eq!(percentile(&[1.0, 2.0, 3.0, 4.0], 95), Some(4.0));
    }

    #[test]
    fn comparison_includes_metrics_missing_from_either_file_and_handles_zero() {
        let a = BTreeMap::from([
            ("before".into(), 5.0),
            ("both".into(), 4.0),
            ("zero".into(), 0.0),
        ]);
        let b = BTreeMap::from([
            ("after".into(), 7.0),
            ("both".into(), 3.0),
            ("zero".into(), 2.0),
        ]);
        let table = compare(&a, &b);
        assert!(table.contains("| before | 5.000 | — | — |"));
        assert!(table.contains("| after | — | 7.000 | — |"));
        assert!(table.contains("| both | 4.000 | 3.000 | -25.0% |"));
        assert!(table.contains("| zero | 0.000 | 2.000 | — |"));
    }
}
