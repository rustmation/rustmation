# Benchmark baseline — 2026-12-10

The first baseline compares the pre-retention Rustmation 0.1.0 release build with n8n 2.7.5 in queue mode. The results are exploratory measurements from an Apple M4 Pro running OrbStack (14 virtual CPUs and about 15.7 GiB of RAM visible to Docker). Both stacks used a two-CPU server, two two-CPU workers with four slots each, Postgres 18, and an nginx mock. The n8n stack also used Valkey. Rustmation was built from the plan 003 worktree based on `100ca80`; the JSON rows identify that worktree as dirty.

| Metric | Rustmation | n8n |
|---|---:|---:|
| Small-flow client p50 / p95 / p99 | 15.1 / 19.7 / 21.0 ms | 14.3 / 19.5 / 29.1 ms |
| Small-flow engine p50 / p95 / p99 | 10.8 / 14.7 / 16.5 ms | 7.0 / 10.0 / 17.0 ms |
| Throughput, 10 clients | 108.8 runs/s | 213.0 runs/s |
| Throughput, 100 clients | 146.5 runs/s | 211.3 runs/s |
| Throughput, 500 clients | 113.2 runs/s | 234.2 runs/s |
| Fanout, 20 runs: wall time / peak worker RSS | 2.39 s / 49.6 MiB | 87.24 s / 758.2 MiB |
| Big data, 3 runs: wall time / peak worker RSS | 4.00 s / 254.7 MiB | 76.03 s / 1,761.4 MiB |
| Big data: logical persisted payload for 3 runs | 65.5 MiB | 203.0 MiB |
| Wait burst: completed / still pending at end of observation | 1,000 / 0 | 8 / 992 |
| Wait burst: mean active slots during 15 s after acceptance | 2.24 | 8.00 |
| Editor data p50 / p99 | 59.1 / 66.4 ms for 50 items | 131.2 / 148.4 ms for the full execution |

Rustmation used about **6.9× less peak worker RSS** on `big-data`. It reached the editor's 200 ms first-page target in this sample. The small-run latency and throughput targets remain unmet: n8n completed about **1.44× as many runs/s** at 100 clients. The n8n 500-client run had one client timeout in 14,551 requests; the database recorded success for that run. Other measured scenarios had zero errors.

Engine latency uses each engine's database timestamps, which bracket different parts of execution. Client completion includes the trigger request and how that engine exposes completion. The Rustmation driver samples timestamps in batches every 5 ms; the n8n client awaits its final webhook response. n8n exposes queue gauges refreshed once per second; short transient peaks can fall between refreshes. Wait-backlog counts are an observation-window result, not a count of failed jobs. Editor timings compare different payloads. RSS covers the worker process and excludes databases, servers, and auxiliary processes. Persisted payload bytes exclude database overhead and WAL.

Reproduce the two runs with `just bench all --output-dir target/baseline` and `just bench all --engine n8n --output-dir target/baseline`. Use `just bench-compare` on the corresponding JSON files.
