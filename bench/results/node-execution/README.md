# Node execution scheduling

These release-build samples compare ordered and opt-in parallel scheduling on the same
Apple M4 Pro / OrbStack host. Each scenario and mode ran 50 times with one client and full
execution data. The stack used one server, two workers with four run slots and one extra
node slot each, and PostgreSQL 18. All runs completed successfully.

| Scenario | Engine p95, ordered | Engine p95, parallel | Change | Successor starts while sibling is running |
|---|---:|---:|---:|---:|
| `fork-join` (100 ms + 100 ms) | 241.4 ms | 152.0 ms | −37.0% | 0/50 → 2/50 |
| `asymmetric-fork` (20 ms + 250 ms) | 315.2 ms | 288.5 ms | −8.5% | 0/50 → 50/50 |

Both modes wrote the same serialized output bytes. Sampled peak RSS per worker was about
2% higher in parallel mode in these two isolated I/O workloads.

Reproduce the two modes (substitute `fork-join` for the symmetric case):

```shell
just bench asymmetric-fork --runs 50 --require-success --output target/bench-results/asymmetric-ordered.json
just bench asymmetric-fork --runs 50 --require-success --parallel-nodes --output target/bench-results/asymmetric-parallel.json
just bench-compare target/bench-results/asymmetric-ordered.json target/bench-results/asymmetric-parallel.json
```

## Ordered-mode controls

The same topology and PostgreSQL settings were used for release builds of the
last pre-pilot revision (`9fd2e95`) and the pilot (`eb2736e`). The pilot was
left in its default ordered mode for these controls.

| Metric | Before, sample 1 | Pilot, sample 1 | Before, sample 2 | Pilot, sample 2 |
|---|---:|---:|---:|---:|
| Small-flow engine p99, 400 runs, 1 client | 104.4 ms | 28.7 ms | 35.8 ms | 24.8 ms |
| Completed runs/s, 100 clients, 18 s | 27.9 | 77.1 | 34.9 | 153.2 |
| Peak sampled Postgres lock waiters at 100 clients | 16 | 16 | 10 | 12 |

Neither ordered control showed a regression. The throughput readings varied
too much to attribute the full observed difference to the scheduler. First
page p99 on 100,000 items was **83.6 ms** before and **60.7 ms** on the pilot
(50 requests each).

## Wider flows and memory

The pilot ran both modes with one client and identical inputs. The wide HTTP
fork used 12 fixture requests of 100 ms each. The wide join read both branches'
75,000 items and wrote all 150,000 in saved-edge order. Its inputs exceeded the
1 MiB overlap threshold. The short and long chains use the same 100,000 items
per node.

| Workload | Runs per mode | Engine p95, ordered → parallel | Peak worker RSS, ordered → parallel | Serialized output per sample, both modes |
|---|---:|---:|---:|---:|
| `wide-fork` | 20 | 1,286.8 → 930.2 ms | 272.7 → 377.8 MiB | 86,740 bytes |
| `wide-join` | 8 | 741.7 → 897.4 ms | 377.7 → 383.3 MiB | 68,555,632 bytes |
| `fanout-items` | 20 | 368.7 → 170.9 ms | 370.0 → 333.0 MiB | 37,850,160 bytes |
| `big-data-short` (2 nodes) | 12 | 565.7 → 455.2 ms | 356.8 → 361.9 MiB | 54,933,384 bytes |
| `big-data` (10 nodes) | 12 | 2,615.1 → 1,547.7 ms | 377.4 → 367.8 MiB | 274,666,920 bytes |

Output storage grew fivefold from the short to the long chain, while peak RSS
grew by 5.8% in ordered mode and 1.6% in parallel mode. These samples include
the process's allocator and runtime. They share workers across successive
workloads, so the wide-fork RSS difference also includes warm-process effects
and is not an isolated cost of parallel admission.

## Two tenants under saturation

Two concurrent `throughput` clients used 80 and 20 connections, respectively,
for 20 seconds against tenants in the same stack. Both tenants queued the
same small workflow. Completed runs per second were 26.2 and 26.3 in the
ordered sample, and 64.0 and 64.6 in the opt-in sample. Initial queue p95
was 4,895 and 1,195 ms in the ordered sample and 1,304 and 295 ms in the
opt-in sample. Peak sampled Postgres lock waiters were 12 and 15 across the two
samples. This fixture checked that the tenant with fewer clients continued to
make progress while both queues were backlogged; its linear workflow does
not measure branch speedup.

The workload and resource counters are available through `just bench`.
For mixed load, start both drivers on the same Compose stack and pass
`--tenant <tenant-uuid>` to the second driver.
