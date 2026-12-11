# Benchmark baseline — 2026-12-10

The first baseline measures the pre-retention Rustmation 0.1.0 release build. The results are exploratory measurements from an Apple M4 Pro running OrbStack (14 virtual CPUs and about 15.7 GiB of RAM visible to Docker). The stack used a two-CPU server, two two-CPU workers with four slots each, Postgres 18, and an nginx mock. The build came from the plan 003 worktree based on `100ca80`; the JSON rows identify that worktree as dirty.

| Metric | Baseline |
|---|---:|
| Small-flow client p50 / p95 / p99 | 15.1 / 19.7 / 21.0 ms |
| Small-flow engine p50 / p95 / p99 | 10.8 / 14.7 / 16.5 ms |
| Throughput, 10 clients | 108.8 runs/s |
| Throughput, 100 clients | 146.5 runs/s |
| Throughput, 500 clients | 113.2 runs/s |
| Fanout, 20 runs: wall time / peak worker RSS | 2.39 s / 49.6 MiB |
| Big data, 3 runs: wall time / peak worker RSS | 4.00 s / 254.7 MiB |
| Big data: logical persisted payload for 3 runs | 65.5 MiB |
| Wait burst: completed / still pending at end of observation | 1,000 / 0 |
| Wait burst: mean active slots during 15 s after acceptance | 2.24 |
| Editor data p50 / p99 | 59.1 / 66.4 ms for 50 items |

This sample met the editor's 200 ms first-page target. All measured scenarios reported zero errors.

Engine latency uses database timestamps. Client completion includes the trigger request and the time until the driver observes completion by sampling timestamps in batches every 5 ms. Wait-backlog counts show how many runs were still pending when the observation window ended. RSS covers the worker process and excludes databases, servers, and auxiliary processes. Persisted payload bytes exclude database overhead and WAL.

Run the suite with `just bench all --output-dir target/baseline`. Use `just bench-compare` on JSON files for the same scenario.
