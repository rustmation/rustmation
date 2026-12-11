# Plan 014 engine measurements

The 003 suite ran on the same host and Docker topology for `6714d9a` (`before/`) and
`cf9743f` (`after/`): two API CPUs, two workers at four slots each, and a two-CPU Postgres
18. Both runs reported zero errors.

| Metric | Before | After |
|---|---:|---:|
| Small-flow client p50 / p99 | 20.10 / 64.25 ms | 14.96 / 20.93 ms |
| Throughput, 10 clients | 73.57 runs/s | 118.63 runs/s |
| Throughput, 100 clients | 83.45 runs/s | 95.73 runs/s |
| Throughput, 500 clients | 86.90 runs/s | 85.03 runs/s |
| Fanout client p99 | 296.03 ms | 157.57 ms |
| Big-data client p99 (3 runs) | 1,904.01 ms | 1,426.70 ms |
| Big-data peak worker RSS | 260.5 MiB | 265.4 MiB |
| Editor first-page p99 | 65.30 ms | 63.81 ms |
| Wait-burst runs still pending at observation end | 470 | 439 |

These are single exploratory runs on a shared development host. The original n8n reference
at 100 clients achieved 211.3 runs/s; the 014 Rustmation result remains below it. The suite
still meets the editor and peak RSS targets using that reference.

Reproduce each suite from its revision with `just bench all --output-dir <directory>`.
