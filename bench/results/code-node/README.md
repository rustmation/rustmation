# Code node overhead

The `native-set` and `wasm-code` scenarios both set `bench` to `"yes"` on one
item. Each ran 200 measured executions, serially, through the same debug
Rustmation server with its embedded worker on an Apple M4 Pro, with isolated
PostgreSQL 18 in Docker. Both recorded 200 successful runs and zero errors.

| Metric | Native Set | WASM Code |
|---|---:|---:|
| Engine completion p50 | 8.53 ms | 12.10 ms |
| Engine completion p95 | 10.66 ms | 15.62 ms |
| Engine completion p99 | 15.74 ms | 16.65 ms |
| Client completion p50 | 14.05 ms | 19.13 ms |
| Client completion p99 | 25.23 ms | 24.89 ms |

These are whole-run times, including queueing and output persistence. The
median engine completion for Code was 3.56 ms higher in this run. This small
debug run does not establish a production tail-latency difference.

Repeat with `just bench native-set` and `just bench wasm-code` for isolated
release stacks. Raw debug measurements: [Set](native-set.json) and
[Code](wasm-code.json).
