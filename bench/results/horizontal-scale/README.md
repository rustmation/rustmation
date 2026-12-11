# Plan 015 scale measurements

The 003 throughput scenario ran for 30 seconds with 100 clients, three API replicas,
and 1, 5 or 20 workers (four slots per worker). The benchmark driver targets the first
API replica. PostgreSQL 18 was limited to two CPUs on the same Apple M4 Pro / OrbStack
development machine. The separate replica smoke test covered failover.

| Workers | Database max connections | Runs/s in window | Client p99 | Errors |
|---:|---:|---:|---:|---:|
| 1 | 100 | 34.17 | 3.53 s | 0 / 1,125 |
| 5 | 100 | 150.17 | 3.24 s | 0 / 4,605 |
| 20 | 100 | 126.93 | 3.01 s | 34 / 3,908 |
| 20 | 200 | 53.87 | 4.57 s | 0 / 1,716 |

The 20-worker run with 100 database connections reported pool timeouts. Its rerun with
200 connections recorded no errors but lower throughput than five workers. These are
single runs on a shared development host; the numbers show that adding workers past
the database and host capacity did not improve throughput in this setup.

Reproduce with:

```shell
BENCH_SERVER_REPLICAS=3 BENCH_WORKER_REPLICAS=5 \
  just bench throughput --clients 100 --seconds 30 --output scale-5.json
BENCH_SERVER_REPLICAS=3 BENCH_WORKER_REPLICAS=20 BENCH_PG_MAX_CONNECTIONS=200 \
  just bench throughput --clients 100 --seconds 30 --output scale-20-tuned.json
```
