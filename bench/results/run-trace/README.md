# Editor run trace

## Initial measurements

Two paired release-build samples on an Apple M4 Pro (OrbStack ARM64) used
PostgreSQL 18, one server and two workers, each with four run slots and one
extra node slot. Both modes used `StartRun` and full execution data; detailed
mode passed the saved graph as an editor draft. None of the runs failed.

| Metric | Basic, sample 1 | Detailed, sample 1 | Basic, sample 2 | Detailed, sample 2 |
|---|---:|---:|---:|---:|
| Engine latency p99, 300 small runs, 1 client | 155.3 ms | 20.6 ms | 22.1 ms | 23.1 ms |
| Completed runs/s, 100 clients, 12 s | 130.3 | 63.7 | 112.9 | 125.3 |
| Engine latency p95, 50 two-branch parallel runs | 138.3 ms | 132.6 ms | 145.5 ms | 133.7 ms |
| Trace page p95 after the fork runs | 50.2 ms | 51.6 ms | 47.7 ms | 49.8 ms |

The 100,000-item editor data fixture returned its first page in 58.9 ms at
p95 and 60.7 ms at p99 (50 requests). The throughput and small-flow results
fluctuated between samples; the data does not establish a stable 5% bound.

## Matched draft requests: baseline

Six pairs on the same host used the `fcf76a6` release binaries, a fresh stack
for every window, and the same draft payload in both modes. A fixture trigger
set the capture flag at insert in both modes. The driver alternated the order,
measured 30 seconds at 100 clients, then ran 400 single-client requests. Each
successful detailed run wrote four segments; basic runs wrote zero. No runs
failed.

| Pair | First mode | Basic runs/s | Detailed runs/s | Change | Basic p99 | Detailed p99 |
|---|---|---:|---:|---:|---:|---:|
| 1 | basic | 132.83 | 98.87 | −25.6% | 16.51 ms | 285.17 ms |
| 2 | detailed | 97.03 | 35.20 | −63.7% | 24.12 ms | 225.63 ms |
| 3 | basic | 40.13 | 83.33 | +107.6% | 36.23 ms | 22.46 ms |
| 4 | detailed | 107.00 | 27.43 | −74.4% | 166.86 ms | 57.21 ms |
| 5 | basic | 122.47 | 94.03 | −23.2% | 16.34 ms | 24.27 ms |
| 6 | detailed | 112.20 | 101.47 | −9.6% | 20.28 ms | 25.02 ms |

Five of six pairs lost more than 5% throughput with detailed capture. The
paired geometric mean was −31.9%, with substantial variation between windows.
Median WAL per run increased from 9,503 to 13,380 bytes.

## Trace writes in the node checkpoint

The worker now commits a completed node's trace with its outputs. The same
six-pair protocol verified four durable segments per detailed run and none per
basic run. All executions succeeded.

| Pair | First mode | Basic runs/s | Detailed runs/s | Change | Basic p99 | Detailed p99 |
|---|---|---:|---:|---:|---:|---:|
| 1 | basic | 117.20 | 125.50 | +7.1% | 21.77 ms | 59.22 ms |
| 2 | detailed | 101.77 | 110.13 | +8.2% | 15.64 ms | 17.65 ms |
| 3 | basic | 108.73 | 107.10 | −1.5% | 202.27 ms | 63.46 ms |
| 4 | detailed | 48.97 | 54.73 | +11.8% | 42.78 ms | 17.11 ms |
| 5 | basic | 89.57 | 68.20 | −23.9% | 237.20 ms | 17.94 ms |
| 6 | detailed | 37.33 | 124.73 | +234.1% | 31.10 ms | 116.06 ms |

Only one of six optimized pairs lost more than 5% throughput. The paired
geometric changes were **+21.7% throughput** and **−30.9% p99 latency**.
The 5th–95th percentiles from resampling the six pairs were −6.2% to +77.5%
for throughput and −72.3% to +65.8% for p99 latency. Those ranges do not
establish the 5% bound. Median WAL was 9,545 bytes per basic run and
12,894 bytes per detailed run.

## Back-to-back windows on warmed stacks

The optimized worker was also tested in four pairs where both modes shared the
same warmed server, workers, and database. Each stack received a 12-second
100-client warmup, then each mode ran 1,500 single-client requests and a
45-second 100-client window. The fixture toggled only the stored capture flag
between modes and verified the expected segment counts. No runs failed.

| Pair | First mode | Basic runs/s | Detailed runs/s | Change | Basic p99 | Detailed p99 |
|---|---|---:|---:|---:|---:|---:|
| 1 | basic | 109.04 | 57.82 | −47.0% | 156.21 ms | 228.64 ms |
| 2 | detailed | 71.82 | 88.58 | +23.3% | 78.34 ms | 37.65 ms |
| 3 | basic | 86.36 | 94.27 | +9.2% | 70.45 ms | 156.63 ms |
| 4 | detailed | 119.40 | 118.27 | −0.9% | 22.43 ms | 29.51 ms |

Paired geometric changes were **−8.3% throughput** and **+19.8% p99 latency**.
The resampled 5th–95th percentiles were −34.5% to +16.0% for throughput
and −29.5% to +80.4% for p99 latency. This comparison still did not establish
the 5% bound. Basic timing stays on by default, with detailed capture available
via `WORMATION_EDITOR_TRACE_DETAIL=true`.

## Budget writes only on overflow

The next four warmed-stack pairs used the same server and worker builds and
applied the allocator migration to each isolated database. PostgreSQL stored
four segments per detailed run and wrote no budget rows across **27,783**
detailed executions. No runs failed.

| Pair | First mode | Basic runs/s | Detailed runs/s | Change | Basic p99 | Detailed p99 |
|---|---|---:|---:|---:|---:|---:|
| 1 | basic | 61.49 | 96.91 | +57.6% | 30.26 ms | 75.80 ms |
| 2 | detailed | 75.18 | 96.04 | +27.8% | 59.70 ms | 138.55 ms |
| 3 | basic | 151.51 | 133.51 | −11.9% | 31.84 ms | 180.39 ms |
| 4 | detailed | 123.27 | 146.76 | +19.1% | 18.79 ms | 51.54 ms |

Median WAL per detailed run fell from 12,799 to 12,031 bytes between warmed
samples. Basic mode wrote 9,472 bytes per run in the new sample. The paired
geometric changes were **+20.6% throughput** and **+208.3% p99 latency**.
Every detailed p99 exceeded the 5% budget. Basic timing remains the default.

## Remeasurement after the M8 roadmap

Four warmed pairs used release images built from `43dbb83` on the same Apple
M4 Pro and OrbStack ARM64 setup. Each pair kept one server, two workers, and
PostgreSQL 18 running for both modes. The fixture changed only the stored
capture flag. Each mode measured 1,500 single-client runs and a 45-second
window at 100 clients after the pair's 12-second warmup.

| Pair | First mode | Basic runs/s | Detailed runs/s | Change | Basic p99 | Detailed p99 |
|---|---|---:|---:|---:|---:|---:|
| 1 | basic | 137.64 | 90.98 | −33.9% | 40.42 ms | 26.62 ms |
| 2 | detailed | 115.24 | 44.82 | −61.1% | 19.81 ms | 34.37 ms |
| 3 | basic | 113.76 | 93.04 | −18.2% | 34.61 ms | 89.47 ms |
| 4 | detailed | 107.93 | 110.64 | +2.5% | 17.72 ms | 17.89 ms |

Paired geometric changes were **−31.9% throughput** and **+31.4% p99
latency**. The resampled 5th–95th percentiles were −50.4% to −8.4% for
throughput and −16.1% to +104.4% for p99 latency. All measured runs
succeeded. Including probes and warmups, PostgreSQL stored exactly four
segments for each of 21,765 detailed runs and zero for the basic runs.
Median WAL per run was 9,439 bytes in basic mode and 12,143 bytes in
detailed mode. The comparison does not establish either 5% bound, so
detailed capture remains opt-in.

## Basic timing against the pre-trace release

The last commit before trace support (`6d08e24`) and the M8 release build
(`43dbb83`) used the same `StartRun` draft workload: Start → Edit Fields →
If → HTTP with full execution data. The four pairs alternated release order.
Each sample used a fresh stack with the same CPU limits, a 12-second warmup,
1,500 single-client runs, and a 45-second 100-client window. All 12,000
latency runs, 38,698 throughput runs (including drain), and 12,931 warmup
runs succeeded. The M8 samples wrote no detailed segments.

| Pair | First release | Pre-trace runs/s | Basic runs/s | Pre-trace p99 | Basic p99 |
|---|---|---:|---:|---:|---:|
| 1 | pre-trace | 149.40 | 90.36 | 46.19 ms | 46.88 ms |
| 2 | basic | 79.47 | 96.36 | 18.79 ms | 34.43 ms |
| 3 | pre-trace | 104.02 | 80.91 | 34.82 ms | 131.37 ms |
| 4 | basic | 124.07 | 117.60 | 67.17 ms | 67.08 ms |

Paired geometric changes were **−14.3% throughput** and **+62.7% small-flow
p99**. The resampled 5th–95th percentiles were −31.4% to +7.2% for throughput
and +1.1% to +170.6% for p99. Median WAL was 9,427 bytes/run pre-trace and
9,432 with basic timing. Neither 5% bound is established. This comparison
measures the change between two releases; it cannot isolate the cost of the
basic timing implementation from other changes between those revisions.

## Basic timing against the immediate pre-trace build

Six alternating pairs compared `6d08e24` with its direct successor `2771f6d`,
the commit that introduced Plan 053. Both release builds used the same
dependency lockfile, compiler and runtime base images, PostgreSQL settings,
and draft requests. The server built from `2771f6d` used the one-line overlay
below to disable the historical draft capture default. The worker from that
revision was unmodified. Each sample used a fresh stack with a 12-second warmup,
1,500 single-client runs, and a 45-second 100-client window.

| Pair | First build | Pre-trace runs/s | Basic runs/s | Pre-trace p99 | Basic p99 |
|---|---|---:|---:|---:|---:|
| 1 | pre-trace | 82.56 | 79.36 | 61.61 ms | 24.91 ms |
| 2 | basic | 77.13 | 151.02 | 36.16 ms | 30.53 ms |
| 3 | pre-trace | 115.02 | 79.62 | 31.07 ms | 41.57 ms |
| 4 | basic | 146.73 | 85.56 | 139.67 ms | 21.48 ms |
| 5 | pre-trace | 134.78 | 135.49 | 47.29 ms | 49.29 ms |
| 6 | basic | 150.53 | 126.67 | 21.06 ms | 32.65 ms |

Paired geometric changes were **−7.1% throughput** and **−30.4% small-flow
p99**. The resampled 5th–95th percentiles were −26.5% to +21.9% and −61.0% to
+15.6%, respectively. Three pairs lost more than 5% throughput and two had
more than 5% higher p99. Neither 5% bound was established, even though
p99 improved on the paired average.

All 103,908 draft runs, including warmups and probes, succeeded with full
data retention and a successful HTTP checkpoint. The baseline had no trace
tables; the basic samples wrote zero segments and zero budget rows. Median
WAL was 9,471 bytes/run before tracing and 9,430 with basic timing. This
comparison isolates the introduction of Plan 053; it does not measure
later changes to the execution path.

## Identical-build control and longer sampling

The control ran four pairs with the same `2771f6d-basic` server and worker
images on both sides. A seeded schedule put each side first twice. Each fresh
stack used a 25-second warmup, 3,000 single-client runs, and a 90-second
100-client window. Host CPU idle was 92–93% during preflight and 64–88%
(median 82%) during the series. macOS reported no thermal or performance
warnings.

| Pair | First label | A runs/s | B runs/s | A p99 | B p99 |
|---|---|---:|---:|---:|---:|
| 1 | B | 91.13 | 96.04 | 19.41 ms | 70.82 ms |
| 2 | A | 113.22 | 125.66 | 32.16 ms | 23.96 ms |
| 3 | A | 125.21 | 132.78 | 22.27 ms | 22.22 ms |
| 4 | B | 101.56 | 110.99 | 26.47 ms | 18.95 ms |

With identical binaries, B measured **7.9% higher throughput** and **18.1%
higher p99** on paired geometric averages. The paired throughput changes
ranged from +5.4% to +11.0%; p99 changes ranged from −28.4% to +264.9%.
All 132,007 draft runs, including warmups and probes, succeeded with full
data retention and no detailed segments. This control demonstrates that
the benchmark on this host can report more than a 5% difference with no
change in code.

The isolated comparison then repeated `6d08e24` versus `2771f6d-basic`
for six pairs, using the same sample lengths and a seeded, balanced order.
The host was 92–93% idle during preflight. During the run the median was
76% idle, but 24 of 475 five-second samples were below 50% idle, including
five at 0%. All pairs are reported; the preflight did not guarantee
steady CPU headroom throughout the run.

| Pair | First build | Pre-trace runs/s | Basic runs/s | Pre-trace p99 | Basic p99 |
|---|---|---:|---:|---:|---:|
| 1 | pre-trace | 102.00 | 76.56 | 18.00 ms | 24.13 ms |
| 2 | basic | 78.77 | 117.12 | 50.59 ms | 29.72 ms |
| 3 | pre-trace | 116.97 | 97.26 | 71.47 ms | 23.05 ms |
| 4 | basic | 103.80 | 127.87 | 27.20 ms | 21.24 ms |
| 5 | basic | 105.24 | 78.33 | 28.82 ms | 32.71 ms |
| 6 | pre-trace | 97.64 | 116.53 | 21.96 ms | 21.94 ms |

Paired geometric changes were **+0.3% throughput** and **−22.0% small-flow
p99**. The resampled 5th–95th percentiles were −16.3% to +20.1% and −44.3%
to +5.2%, respectively. All 184,980 draft runs, including warmups and probes,
succeeded with full retention and a successful HTTP checkpoint. Neither
build wrote detailed segments. Median WAL was 9,395 bytes/run pre-trace
and 9,417 in basic mode. The adverse bounds still exceed 5%; taken with
the identical-build control, this setup did not resolve differences at
the required precision. Detailed capture remains opt-in.

## PostgreSQL write profile

On `43dbb83`, `pg_stat_statements` tracked top-level and nested SQL in two
alternating 25-second throughput pairs at 100 clients. The stack and draft
payload stayed the same across modes. All samples succeeded; including probes
and warmup, the database recorded 27,556 segments for 6,889 detailed runs,
zero for 4,271 basic runs, and no budget rows.

| Statement | Basic mean time | Detailed mean time | Basic WAL/call | Detailed WAL/call |
|---|---:|---:|---:|---:|
| Node completion checkpoint | 0.111–0.132 ms | 0.145–0.151 ms | 646–649 B | 1,300–1,309 B |
| Trace sequence lookup | — | 0.008 ms | — | 0 B |
| Trace segment insert | — | 0.017–0.018 ms | — | 657–660 B |

The segment insert accounts for essentially all of the extra checkpoint WAL,
about 2.6 kB per four-node run. Top-level checkpoint numbers already include
the nested statements. Queue claims and the client's completion-poll query
both varied substantially between samples. These measurements attribute the
extra write volume; they do not establish its effect on end-to-end throughput
or p99 under uninstrumented load.

## Uninstrumented retest through the server setting

Four more pairs used release build `43dbb83` on the same host, with a fresh
stack per sample and no profiling extension or benchmark capture trigger.
The benchmark set `WORMATION_EDITOR_TRACE_DETAIL` at server startup and
alternated mode order. Each sample used the same 12-second warmup, 1,500
single-client runs, and a 45-second 100-client window.

| Pair | First mode | Basic runs/s | Detailed runs/s | Change | Basic p99 | Detailed p99 |
|---|---|---:|---:|---:|---:|---:|
| 1 | basic | 82.04 | 85.47 | +4.2% | 39.83 ms | 20.00 ms |
| 2 | detailed | 133.36 | 142.42 | +6.8% | 21.39 ms | 20.77 ms |
| 3 | basic | 124.87 | 105.98 | −15.1% | 21.80 ms | 41.84 ms |
| 4 | detailed | 133.27 | 113.78 | −14.6% | 40.67 ms | 138.75 ms |

Paired geometric changes were **−5.2% throughput** and **+33.7% small-flow
p99**. The resampled 5th–95th percentiles were −14.8% to +4.8% and −29.8% to
+149.2%, respectively. Median WAL was 9,428 bytes/run in basic mode and
12,068 in detailed mode. All runs, including warmups and probes, executed the
HTTP step with full data retention. The 34,535 basic runs wrote zero
segments; the 32,353 detailed runs wrote 129,412 segments and no budget rows.
Neither 5% bound was established. Detailed capture remains opt-in.

## Reproduce the comparison

Use a checkout from before the Wormation rename for the historical images and
driver commands below. The newer benchmark driver targets the `wormation.v1` API.

The current benchmark sends the same draft payload for `--capture basic` and
`--capture detailed` and checks the reported capture mode before measuring.
The comparison script sets `RUSTMATION_EDITOR_TRACE_DETAIL` on the
benchmark server and balances the order across pairs.

For a pre-trace comparison, build images from `2771f6d^` (the last commit
without the trace API) and the revision under test. The `pre-trace` driver
mode uses the same draft `StartRun` path and waits for the probe run to
finish without calling `ListRunTrace`.

```shell
for revision in 2771f6d^ 2771f6d 43dbb83; do
  commit=$(git rev-parse "$revision")
  tag=$(git rev-parse --short "$commit")
  for target in server worker; do
    git archive "$commit" | docker build --target "$target" -f docker/Dockerfile \
      --build-arg "RUSTMATION_BUILD_COMMIT=$commit" -t "rustmation-check-$target:$tag" -
  done
done
cargo build --locked --release -p rustmation-bench
bash bench/trace-compare.sh pre-trace 6d08e24 43dbb83 target/bench-results/pre-trace
bash bench/trace-compare.sh detailed 43dbb83 43dbb83 target/bench-results/detailed
```

To isolate the original Plan 053 change, compare the pre-trace commit to its
immediate successor, `2771f6d`. That historical build automatically enabled
detailed capture for drafts, so use the following one-line patch in an
exported source tree. Only the server image needs this patch; the worker is
the unmodified `2771f6d` build.

```shell
commit=$(git rev-parse 2771f6d)
source=$(mktemp -d)
git archive "$commit" | tar -xf - -C "$source"
patch -d "$source" -p1 <<'PATCH'
--- a/crates/app/src/runs.rs
+++ b/crates/app/src/runs.rs
@@ -82,7 +82,7 @@
         node: Some(&trigger.id),
         settings: input.settings.or(Some(&saved.settings.0)),
         stop_node: input.target_node,
-        trace_detail: input.draft.is_some(),
+        trace_detail: false,
         version: (definition == &saved.definition.0
             && input
                 .settings
PATCH
docker build --target server -f "$source/docker/Dockerfile" \
  --build-arg "RUSTMATION_BUILD_COMMIT=$commit" -t rustmation-check-server:2771f6d-basic "$source"
docker tag rustmation-check-worker:2771f6d rustmation-check-worker:2771f6d-basic
bash bench/trace-compare.sh pre-trace 6d08e24 2771f6d-basic target/bench-results/trace-introduction 6
```

For an identical-build control, give `control` the same basic-mode image tag on
both sides. `BENCH_TRACE_ORDER_SEED` shuffles a balanced schedule, and
`order.txt` records which side ran first in each pair. The warmup, latency
sample size, and throughput window can be increased for both series:

```shell
export BENCH_TRACE_WINDOW_SECONDS=90 BENCH_TRACE_WARMUP_SECONDS=25 BENCH_TRACE_LATENCY_RUNS=3000
BENCH_TRACE_ORDER_SEED=5301 bash bench/trace-compare.sh control 2771f6d-basic 2771f6d-basic target/bench-results/trace-control 4
BENCH_TRACE_ORDER_SEED=5302 bash bench/trace-compare.sh pre-trace 6d08e24 2771f6d-basic target/bench-results/trace-randomized 6
```

In a separate run, `bash bench/trace-profile.sh 43dbb83 target/bench-results/trace-profile`
records `pg_stat_statements` time and WAL with and without detailed capture.
Nested statements are included in their caller's time and must not be added
to it. Use uninstrumented stacks for the performance gates.

On the current checkout, measure basic and detailed capture with:

```shell
WORMATION_EDITOR_TRACE_DETAIL=false just bench throughput --capture basic --clients 100 --seconds 30 --require-success --output target/bench-results/trace-throughput-basic.json
WORMATION_EDITOR_TRACE_DETAIL=true just bench throughput --capture detailed --clients 100 --seconds 30 --require-success --output target/bench-results/trace-throughput-detailed.json
just bench-compare target/bench-results/trace-throughput-basic.json target/bench-results/trace-throughput-detailed.json
WORMATION_EDITOR_TRACE_DETAIL=false just bench latency-small --capture basic --runs 400 --require-success --output target/bench-results/trace-latency-basic.json
WORMATION_EDITOR_TRACE_DETAIL=true just bench latency-small --capture detailed --runs 400 --require-success --output target/bench-results/trace-latency-detailed.json
just bench-compare target/bench-results/trace-latency-basic.json target/bench-results/trace-latency-detailed.json
WORMATION_EDITOR_TRACE_DETAIL=true just bench fork-join --capture detailed --parallel-nodes --runs 50 --require-success
just bench editor-page --runs 50 --require-success
```
