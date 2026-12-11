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
2% higher in parallel mode in both scenarios. These are isolated I/O workloads; a
mixed-tenant load test and wide-input memory measurements are still pending.

Reproduce the two modes (substitute `fork-join` for the symmetric case):

```shell
just bench asymmetric-fork --runs 50 --require-success --output target/bench-results/asymmetric-ordered.json
just bench asymmetric-fork --runs 50 --require-success --parallel-nodes --output target/bench-results/asymmetric-parallel.json
just bench-compare target/bench-results/asymmetric-ordered.json target/bench-results/asymmetric-parallel.json
```
