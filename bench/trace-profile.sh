#!/usr/bin/env bash
# Collect PostgreSQL statement and WAL attribution in both capture modes.
# Use trace-compare.sh or an uninstrumented stack for gate measurements.
set -euo pipefail

tag=${1:?image tag required}
out=${2:?results directory required}
seconds=${BENCH_TRACE_PROFILE_SECONDS:-25}
driver=${BENCH_DRIVER:-target/release/rustmation-bench}
mkdir -p "$out"
cat > "$out/profile-compose.yml" <<YAML
services:
  server:
    image: rustmation-check-server:$tag
  worker:
    image: rustmation-check-worker:$tag
  postgres:
    command:
      - postgres
      - -c
      - max_connections=${BENCH_PG_MAX_CONNECTIONS:-100}
      - -c
      - shared_preload_libraries=pg_stat_statements
      - -c
      - pg_stat_statements.track=all
YAML
compose=(docker compose -p "rustmation-trace-profile-$$" -f bench/compose.yml -f "$out/profile-compose.yml" --profile bench)
trap '"${compose[@]}" down -v >&2' EXIT
export RUSTMATION_EDITOR_TRACE_DETAIL=false BENCH_ENGINE_VERSION=$tag
export BENCH_TOPOLOGY='One 2-CPU server, two 2-CPU workers (4 run slots each), PostgreSQL 18 (2 CPUs) with pg_stat_statements.track=all'
"${compose[@]}" up -d --wait --no-build --scale worker=2 > "$out/stack.log" 2>&1
BENCH_URL="http://$("${compose[@]}" port server 8080)"
BENCH_DATABASE_URL="postgres://bench:bench@$("${compose[@]}" port postgres 5432)/bench"
export BENCH_URL BENCH_DATABASE_URL
curl -fsS --max-time 5 --retry 30 --retry-all-errors --retry-delay 1 "$BENCH_URL/readyz" >/dev/null 2>> "$out/stack.log"

sql() { "${compose[@]}" exec -T postgres psql -v ON_ERROR_STOP=1 -U bench -d bench "$@"; }
sql > "$out/setup.log" <<'SQL'
CREATE EXTENSION pg_stat_statements;
CREATE FUNCTION bench_capture() RETURNS trigger LANGUAGE plpgsql AS
$$ BEGIN NEW.trace_detail := false; RETURN NEW; END; $$;
CREATE TRIGGER bench_capture BEFORE INSERT ON runs FOR EACH ROW EXECUTE FUNCTION bench_capture();
SQL

sample() {
  local mode=$1 name=$2 duration=$3
  if ! "$driver" run throughput --capture "$mode" --clients 100 --seconds "$duration" --require-success \
      --output "$out/$name.json" > "$out/$name.log" 2>&1; then
    cat "$out/$name.log" >&2
    return 1
  fi
}
sample basic warmup 12
for window in 1 2; do
  modes=(basic detailed)
  if ((window == 2)); then modes=(detailed basic); fi
  for mode in "${modes[@]}"; do
    toggle=false
    if [[ $mode == detailed ]]; then toggle=true; fi
    sql >> "$out/setup.log" <<SQL
CREATE OR REPLACE FUNCTION bench_capture() RETURNS trigger LANGUAGE plpgsql AS
\$\$ BEGIN NEW.trace_detail := $toggle; RETURN NEW; END; \$\$;
SELECT pg_stat_statements_reset();
SQL
    name="$window-$mode"
    sample "$mode" "$name" "$seconds"
    sql -A -t > "$out/$name.csv" <<'SQL'
COPY (
    SELECT toplevel, calls, total_exec_time, mean_exec_time, rows,
           shared_blks_hit, shared_blks_read, shared_blks_dirtied,
           wal_records, wal_bytes, regexp_replace(trim(query), '\s+', ' ', 'g') AS query
      FROM pg_stat_statements
     WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database())
     ORDER BY total_exec_time DESC
) TO STDOUT WITH (FORMAT CSV, HEADER);
SQL
    cat "$out/$name.log"
    python3 - "$out/$name.csv" <<'PY'
import csv
import sys

with open(sys.argv[1], newline="") as raw:
    rows = list(csv.DictReader(raw))
for row in rows:
    query = row["query"].lower()
    if "with owner as" in query and "insert into node_run_outputs" in query:
        label = "node checkpoint (includes any nested trace work)"
    elif query.startswith("select sequence +"):
        label = "nested trace sequence lookup"
    elif query.startswith("insert into run_trace_segments"):
        label = "nested trace segment insert"
    else:
        continue
    print(f"{label}: {row['calls']} calls, {float(row['mean_exec_time']):.3f} ms/call, "
          f"{int(row['wal_bytes']) / int(row['calls']):.0f} WAL bytes/call")
PY
  done
done
sql -t -A -F '|' -c "SELECT count(*) FILTER (WHERE trace_detail), count(*) FILTER (WHERE NOT trace_detail),
    (SELECT count(*) FROM run_trace_segments), (SELECT count(*) FROM run_trace_budget) FROM runs" |
  tee "$out/run-counts.txt"
IFS='|' read -r detailed basic segments budgets < "$out/run-counts.txt"
[[ $detailed -gt 0 && $basic -gt 0 && $segments -eq $((detailed * 4)) && $budgets -eq 0 ]]
