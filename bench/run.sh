#!/usr/bin/env bash
set -euo pipefail

scenario=${1:-latency-small}
if (( $# > 0 )); then shift; fi
engine=rustmation
out_dir="${CARGO_TARGET_DIR:-target}/bench-results"
out_file=
args=()
workers=${BENCH_WORKER_REPLICAS:-2}
servers=${BENCH_SERVER_REPLICAS:-1}
while (( $# > 0 )); do
  case "$1" in
    --engine) engine=$2; shift 2 ;;
    --output-dir) out_dir=$2; shift 2 ;;
    --output) out_file=$2; shift 2 ;;
    *) args+=("$1"); shift ;;
  esac
done
if [[ "$scenario" == all && -n "$out_file" ]]; then
  echo "Use --output-dir with the full benchmark suite" >&2
  exit 2
fi

case "$engine" in
  rustmation)
    if [[ ! "$workers" =~ ^[1-9][0-9]*$ || ! "$servers" =~ ^[1-9][0-9]*$ ]]; then
      echo "BENCH_WORKER_REPLICAS and BENCH_SERVER_REPLICAS must be positive integers" >&2
      exit 2
    fi
    compose=(docker compose -p "rustmation-bench-$$" -f bench/compose.yml --profile bench)
    server_port=8080
    ;;
  n8n)
    compose=(docker compose -p "rustmation-reference-$$" -f bench/n8n/compose.yml)
    server_port=5678
    export BENCH_ENGINE_VERSION=2.7.5
    ;;
  *) echo "Unknown benchmark engine: $engine" >&2; exit 2 ;;
esac

cargo build --locked --release -p rustmation-bench >&2
driver="${CARGO_TARGET_DIR:-target}/release/rustmation-bench"

# Only the uniquely named benchmark project is removed.
cleanup() {
  local result=$?
  if (( result != 0 )); then "${compose[@]}" logs --tail=15 >&2; fi
  "${compose[@]}" down -v >&2 || true
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [[ "$engine" == rustmation ]]; then
  if [[ ${BENCH_TRACE:-0} == 1 ]]; then
    compose+=(--profile observability)
    export BENCH_OTLP_ENDPOINT=http://jaeger:4317
  else
    export BENCH_OTLP_ENDPOINT=
  fi
  "${compose[@]}" up -d --wait --build --scale "server=$servers" --scale "worker=$workers" >&2
else
  workers=2
  servers=1
  "${compose[@]}" up -d --wait >&2
fi
export BENCH_TOPOLOGY="$servers server replicas (2 CPUs each; driver uses replica 1); $workers workers (2 CPUs and 4 slots each); Postgres 18 (2 CPUs); nginx mock (1 CPU)"
if [[ "$engine" == n8n ]]; then
  BENCH_TOPOLOGY+="; Valkey 8.1 (1 CPU)"
else
  BENCH_TOPOLOGY+="; Postgres max_connections=${BENCH_PG_MAX_CONNECTIONS:-100}"
fi

export BENCH_URL="http://$("${compose[@]}" port --index 1 server "$server_port")"
export BENCH_DATABASE_URL="postgres://bench:bench@$("${compose[@]}" port postgres 5432)/bench"
export BENCH_WORKER_CONTAINERS
BENCH_WORKER_CONTAINERS=$("${compose[@]}" ps -q worker | paste -sd ',' -)

if [[ "$engine" == rustmation ]]; then
  export BENCH_WORKER_METRICS
  BENCH_WORKER_METRICS=$(
    for (( index=1; index<=workers; index++ )); do
      echo "http://$("${compose[@]}" port --index "$index" worker 9091)/metrics"
    done | paste -sd ',' -
  )
  ready="$BENCH_URL/healthz"
else
  ready="$BENCH_URL/healthz/readiness"
fi

if ! curl --silent --show-error --fail --max-time 5 --retry 30 --retry-all-errors --retry-delay 1 "$ready" >/dev/null; then
  echo "Benchmark API did not become ready: $ready" >&2
  exit 1
fi
if [[ "$engine" == n8n ]]; then
  # n8n reports readiness before it finishes registering published webhooks.
  # A small execution also proves the queue workers can take a job.
  curl --silent --show-error --fail --max-time 10 --retry 30 --retry-all-errors --retry-delay 1 \
    -H 'content-type: application/json' --data '{}' "$BENCH_URL/webhook/bench-latency" >/dev/null
fi
if [[ ${BENCH_TRACE:-0} == 1 && "$engine" == rustmation ]]; then
  echo "Benchmark Jaeger: http://$("${compose[@]}" port jaeger 16686)" >&2
fi

if [[ -z ${BENCH_MACHINE:-} ]]; then
  host_cpu=$(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)
  host_cpu=${host_cpu:-$(uname -m)}
  docker_host=$(docker info --format '{{.OperatingSystem}}; {{.Architecture}}; {{.NCPU}} CPUs; {{.MemTotal}} bytes RAM')
  export BENCH_MACHINE="$(uname -s) $host_cpu; $docker_host"
fi

run() {
  local name=$1
  local suffix=$2
  local output=()
  shift 2
  if [[ -n "$out_file" ]]; then
    output=(--output "$out_file")
  elif [[ -n "$out_dir" ]]; then
    output=(--output "$out_dir/$engine-$name$suffix.json")
  fi
  "$driver" run "$name" --engine "$engine" "${output[@]}" "$@" "${args[@]}"
}

if [[ "$scenario" == all ]]; then
  run latency-small ""
  for clients in 10 100 500; do run throughput "-$clients" --clients "$clients"; done
  run fanout-items ""
  run big-data ""
  run editor-page ""
  run wait-heavy ""
else
  run "$scenario" ""
fi
