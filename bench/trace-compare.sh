#!/usr/bin/env bash
# Compare release stacks with identical draft workloads and balanced pair order.
# Images: rustmation-check-{server,worker}:<git-sha> (see results/run-trace/README.md).
set -euo pipefail

comparison=${1:?comparison required: control, pre-trace, or detailed}
baseline=${2:?baseline image tag required}
current=${3:?current image tag required}
out=${4:?results directory required}
pairs=${5:-4}
seconds=${BENCH_TRACE_WINDOW_SECONDS:-45}
warmup_seconds=${BENCH_TRACE_WARMUP_SECONDS:-12}
latency_runs=${BENCH_TRACE_LATENCY_RUNS:-1500}
driver=${BENCH_DRIVER:-target/release/rustmation-bench}
mkdir -p "$out"
active=()
trap 'if ((${#active[@]})); then "${active[@]}" down -v >&2; fi' EXIT
export BENCH_TOPOLOGY='One 2-CPU server, two 2-CPU workers (4 run slots each), PostgreSQL 18 (2 CPUs); a fresh stack for each sample'
docker_host=$(docker info --format '{{.OperatingSystem}}; {{.Architecture}}')
BENCH_MACHINE="$(uname -s) $(sysctl -n machdep.cpu.brand_string 2>/dev/null || uname -m); $docker_host"
export BENCH_MACHINE

case "$comparison" in
  control)
    if [[ $baseline != "$current" ]]; then
      echo "The identical-build control requires the same image tag on both sides." >&2
      exit 2
    fi
    left=basic-a
    right=basic-b
    ;;
  pre-trace) left=pre-trace; right=basic ;;
  detailed) left=basic; right=detailed ;;
  *) echo "Unknown comparison: $comparison" >&2; exit 2 ;;
esac

python3 - "$left" "$right" "$pairs" "${BENCH_TRACE_ORDER_SEED:-}" > "$out/order.txt" <<'PY'
import random
import sys

left, right, count, seed = sys.argv[1:]
count = int(count)
if count < 1:
    sys.exit("At least one comparison pair is required.")
first = [left, right] * (count // 2) + ([left] if count % 2 else [])
if seed:
    random.Random(int(seed)).shuffle(first)
print("\n".join(first))
PY
first_modes=()
while IFS= read -r mode; do
  first_modes+=("$mode")
done < "$out/order.txt"

for ((pair=1; pair<=pairs; pair++)); do
  modes=("$left" "$right")
  if [[ ${first_modes[pair-1]} == "$right" ]]; then modes=("$right" "$left"); fi
  for mode in "${modes[@]}"; do
    tag=$baseline
    if [[ $mode == "$right" ]]; then tag=$current; fi
    export BENCH_ENGINE_VERSION=$tag RUSTMATION_EDITOR_TRACE_DETAIL=false
    if [[ $mode == detailed ]]; then export RUSTMATION_EDITOR_TRACE_DETAIL=true; fi
    capture=$mode
    if [[ $comparison == control ]]; then capture=basic; fi
    prefix="$out/$pair-$mode"
    printf 'Starting pair %s %s (%s) at %s\n' "$pair" "$mode" "$tag" "$(date -u +%FT%TZ)"
    cat > "$prefix-images.yml" <<YAML
services:
  server:
    image: rustmation-check-server:$tag
  worker:
    image: rustmation-check-worker:$tag
YAML
    active=(docker compose -p "rustmation-trace-compare-$$-$pair-$mode" -f bench/compose.yml -f "$prefix-images.yml" --profile bench)
    "${active[@]}" up -d --wait --no-build --scale worker=2 > "$prefix-stack.log" 2>&1
    BENCH_URL="http://$("${active[@]}" port server 8080)"
    BENCH_DATABASE_URL="postgres://bench:bench@$("${active[@]}" port postgres 5432)/bench"
    export BENCH_URL BENCH_DATABASE_URL
    curl -fsS --max-time 5 --retry 30 --retry-all-errors --retry-delay 1 "$BENCH_URL/readyz" >/dev/null 2>> "$prefix-stack.log"

    run() {
      local scenario=$1 sample=$2
      shift 2
      if ! "$driver" run "$scenario" --capture "$capture" --require-success --output "$prefix-$sample.json" "$@" > "$prefix-$sample.log" 2>&1; then
        cat "$prefix-$sample.log" >&2
        return 1
      fi
    }
    run throughput warmup --clients 100 --seconds "$warmup_seconds"
    run latency-small latency-small --runs "$latency_runs"
    run throughput throughput --clients 100 --seconds "$seconds"
    sql() { "${active[@]}" exec -T postgres psql -v ON_ERROR_STOP=1 -At -U bench -d bench "$@"; }
    total=$(sql -c 'SELECT count(*) FROM runs')
    expected=$(sql -c "SELECT count(*) FROM runs WHERE mode = 'manual' AND data_policy = 'full' AND status = 'succeeded'")
    http=$(sql -c "SELECT count(*) FROM node_runs WHERE node_id = 'http' AND status = 'succeeded'")
    [[ $total -gt 0 && $total -eq $expected && $total -eq $http ]]
    case "$capture" in
      pre-trace)
        [[ $(sql -c "SELECT to_regclass('run_trace_segments') IS NULL") == t ]]
        segments=0
        ;;
      basic|detailed)
        detailed=$(sql -c 'SELECT count(*) FROM runs WHERE trace_detail')
        segments=$(sql -c 'SELECT count(*) FROM run_trace_segments')
        [[ $(sql -c 'SELECT count(*) FROM run_trace_budget') == 0 ]]
        if [[ $capture == basic ]]; then
          [[ $detailed -eq 0 && $segments -eq 0 ]]
        else
          [[ $detailed -eq $total && $segments -eq $((total * 4)) ]]
        fi
        ;;
    esac
    printf 'Verified %s full-data draft runs with successful HTTP checkpoints, %s trace segments\n' "$total" "$segments" | tee -a "$prefix-stack.log"
    python3 - "$prefix" "$pair" "$mode" <<'PY'
import json
import sys
from pathlib import Path

prefix, pair, mode = sys.argv[1:]
def stats(sample):
    return json.loads(Path(f"{prefix}-{sample}.json").read_text())["measurements"]

throughput = stats("throughput")
latency = stats("latency-small")
print(f"pair {pair} {mode:9} {throughput['runs_per_second']:7.2f} runs/s; "
      f"engine p99 {latency['engine_completion_p99_ms']:6.2f} ms; "
      f"WAL/run {throughput['db_wal_bytes']/throughput['succeeded_in_db']:7.0f} B", flush=True)
PY
    "${active[@]}" down -v >> "$prefix-stack.log" 2>&1
    active=()
  done
done
