# ComputeForge

A polyglot Kubernetes-native distributed computing and real-time
observability platform. Users submit computational workloads; a Rust
orchestrator partitions them into parallel tasks executed by C++
workers as Kubernetes Jobs; Django persists authoritative records; a
C# telemetry service streams live progress over SignalR; a Next.js
dashboard visualizes everything. No simulated execution, no fake
metrics: every state the UI shows comes from a real backend run.

## What it does

- **Submit a Monte Carlo Pi job** (sequential, multithreaded, or
  distributed across Kubernetes worker pods) and watch it progress
  live: per-task sample counts, event timeline, alerts, and the final
  aggregated result — raw hits and samples summed across partitions,
  never averaged estimates.
- **Observe the platform itself**: cluster health, NATS JetStream
  state, recent jobs, alerts, and benchmarks, all from real data.
- **Recover honestly**: cancellation, orchestrator and telemetry
  restarts, duplicate deliveries, and worker failures are handled
  and reported with their real outcomes, including the cases that
  cannot run without a cluster.

## Stack

| Layer | Technology |
| --- | --- |
| Frontend | Next.js 15.5 + React 19 + TypeScript + Tailwind v4 |
| Control plane | Django 5.1 + DRF + PostgreSQL 16 + JWT (SimpleJWT) |
| Orchestrator | Rust + Tokio + kube-rs + async-nats |
| Workers | C++20 + OpenMP + CMake |
| Telemetry | C# + .NET 10 + ASP.NET Core + SignalR |
| Events | NATS JetStream |
| Runtime | Kubernetes (k3d/kind locally), Docker Compose for dev |

No AWS, no paid APIs. Local run on an Apple Silicon Mac (ARM64). All
images are multi-arch; do not use x86 emulation unless unavoidable.

## Architecture

```mermaid
flowchart LR
    U[User / Browser] --> FE[Next.js dashboard]
    FE -->|REST + JWT| DJ[Django control plane]
    FE -->|SignalR| TE[C# telemetry service]
    DJ -->|PostgreSQL| PG[(PostgreSQL)]
    DJ -->|publish| NJ[NATS JetStream]
    NJ -->|commands| OR[Rust orchestrator]
    OR -->|create/watch| K8s[Kubernetes Jobs]
    K8s -->|run| W[C++ Monte Carlo worker]
    OR -->|events| NJ
    NJ -->|events| TE
    TE -->|seed / enrich| DJ
```

- **Django is authoritative** for jobs, tasks, results, and events.
  The orchestrator is the only component that writes to Kubernetes.
  Telemetry projections are derived, never authoritative.
- **Events flow through NATS JetStream** (streams `COMPUTE_JOBS`,
  `COMPUTE_EVENTS`). Delivery is at-least-once; every consumer
  deduplicates by event id and acks only after durable acceptance.
- **Aggregation sums raw hits/samples** across task partitions. The
  first valid RESULT per task wins; duplicates are excluded.
- **Partitioning is exact**: the sample count splits with the
  remainder to the earliest partitions, seeds are `base + index`,
  and Job names are deterministic (`cf-<uuid8>-t<partition>`).

See `docs/architecture.md` for the full design, `docs/api-design.md`
for the REST API, `docs/event-contracts.md` for the NATS contract,
and `docs/database-design.md` for the schema.

## Quick start (Mac)

```bash
cp .env.example .env        # fill in real values; never commit .env
./scripts/bootstrap.sh      # check prerequisites (docker, kubectl, k3d)
./scripts/create-cluster.sh # k3d single-node cluster (needs Docker)
./scripts/build-images.sh   # build all 5 service images
./scripts/load-images.sh    # import images into the k3d cluster
./scripts/deploy.sh         # apply manifests, wait for rollouts
./scripts/status.sh         # cluster + endpoint health
kubectl -n computeforge port-forward svc/django 8000:8000
kubectl -n computeforge port-forward svc/frontend 3000:3000
```

Local dev without a cluster (Compose — Django, NATS, Postgres,
telemetry, orchestrator, frontend; jobs fail honestly with
`kubernetes_unavailable` because there is no cluster):

```bash
docker compose -f infrastructure/docker-compose.yml up --build
```

To tear down: `./scripts/cleanup.sh` — it asks for explicit
confirmation before deleting a cluster or Compose volumes and never
touches unrelated resources.

## Services (local, no cluster)

| Service | Command | Port |
| --- | --- | --- |
| PostgreSQL 16 | `~/pg/bin/pg_ctl -D ~/pg-data -l ~/pg-data/log start` | 5432 |
| NATS JetStream | `~/nats-server -js -sd ~/nats-data -p 4222` | 4222 |
| Django API | `cd api-gateway && .venv/bin/python manage.py runserver 127.0.0.1:8000` | 8000 |
| Django event consumer | `cd api-gateway && .venv/bin/python manage.py consume_events` | — |
| Rust orchestrator | `cd orchestrator && cargo run --release` | 8081 |
| C# telemetry | `cd telemetry-service && dotnet run --project ComputeForge.Api -c Release` | 5000 |
| Frontend | `cd frontend && npm run build && npm start` | 3000 |

Services started as nohup processes in this VM do **not** survive a
restart — check and restart each one. After a VM restart, the
PostgreSQL data under ephemeral `/var` is lost: recreate the database,
re-apply migrations, and recreate test users. NATS data under
`~/nats-data` survives.

## Example requests

Register and log in:

```bash
curl -s -X POST http://127.0.0.1:8000/api/v1/auth/register \
  -H 'Content-Type: application/json' \
  -d '{"name":"Demo","email":"demo@computeforge.local","password":"demo-password-123"}'
curl -s -X POST http://127.0.0.1:8000/api/v1/auth/login \
  -H 'Content-Type: application/json' \
  -d '{"email":"demo@computeforge.local","password":"demo-password-123"}'
```

Submit a distributed Monte Carlo job (1M samples, 4 workers):

```bash
TOKEN=<access token from login>
curl -s -X POST http://127.0.0.1:8000/api/v1/jobs \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"name":"pi-1m","algorithm":"MONTE_CARLO_PI",
       "parameters":{"samples":1000000,"seed":42},
       "execution":{"mode":"DISTRIBUTED","workers":4,"threadsPerWorker":2,
       "cpuRequestMillicores":250,"cpuLimitMillicores":1000,
       "memoryRequestMiB":64,"memoryLimitMiB":256,
       "maxRetries":1,"timeoutSeconds":300}}'
```

Watch it (telemetry summary, replace `<job-id>`):

```bash
curl -s http://127.0.0.1:5000/api/v1/telemetry/jobs/<job-id>/summary \
  -H "Authorization: Bearer $TOKEN"
```

Cancel it:

```bash
curl -s -X POST http://127.0.0.1:8000/api/v1/jobs/<job-id>/cancel \
  -H "Authorization: Bearer $TOKEN"
```

Run the C++ worker directly (no cluster needed):

```bash
./compute-engine/build/compute-worker --samples 1000000 --threads 4 --seed 42
```

## Workflow contract

Job states: CREATED, QUEUED, SCHEDULING, RUNNING, AGGREGATING, COMPLETED,
FAILED, CANCELLING, CANCELLED, TIMED_OUT. Task states: PENDING, SUBMITTED,
RUNNING, SUCCEEDED, FAILED, RETRYING, CANCELLED. Terminal states are never
overwritten by stale events; repeated events are idempotent. Exactly-once
execution is not claimed.

Job ownership is enforced everywhere: cross-user access answers 404,
never 403. Auth tokens travel only in the `Authorization: Bearer` header.
The one retry rule: the Kubernetes Job's `backoffLimit` — the
orchestrator never creates a second Job for a failed task.

## Design system

Dark charcoal only, grounded in `docs/DESIGN_REFERENCES.md` (Grafana /
Linear / Vercel patterns). Canvas `#111217`, surface `#181b1f`, accents
blue `#5794f2` and cyan `#22d3ee`. Inter for UI, JetBrains Mono for IDs,
logs, and JSON. Tokens live in `frontend/app/globals.css` as Tailwind v4
`@theme` tokens — never hardcode hex in components. Shared shell: 240px
sidebar, 48px top bar, bottom status bar. See `AGENTS.md` for the full
rules.

## Repository layout

- `frontend/` — Next.js app (`app/`, `components/`, `lib/`, `stores/`, `types/`)
- `api-gateway/` — Django project (`config/`, `apps/`), `tests/`
- `orchestrator/` — Rust service (`src/`, `tests/`)
- `compute-engine/` — C++ worker (`include/`, `src/`, `tests/`)
- `telemetry-service/` — .NET solution (`ComputeForge.Api/`, `ComputeForge.Core/`, `ComputeForge.Infrastructure/`, `ComputeForge.Tests/`)
- `shared-contracts/` — JSON Schemas for events, job requests, results
- `infrastructure/kubernetes/` — namespaces, deployments, services, RBAC
- `infrastructure/docker-compose.yml` — local dev stack
- `scripts/` — `bootstrap.sh`, `create-cluster.sh`, `build-images.sh`, `load-images.sh`, `deploy.sh`, `status.sh`, `benchmark.sh`, `cleanup.sh`
- `benchmarks/` — local benchmark records (`.ndjson`) and harness
- `tests/e2e/` — the 26-step end-to-end procedure and API driver
- `docs/` — architecture, API, events, database, compute engine,
  orchestration, telemetry, Kubernetes, security, benchmarking,
  troubleshooting, and `DELIVERY.md`

## Test and benchmark results (measured, this VM)

| Suite | Result |
| --- | --- |
| Django pytest | 36 passed |
| Rust cargo test | 35 passed |
| C++ ctest | 2/2 passed |
| .NET build | 0 errors, 0 warnings |
| .NET `dotnet test` | **UNVERIFIED** — testhost never connects in this VM; run on the Mac |
| Frontend lint / tsc / build | 0 errors, 0 warnings; build passes |
| Real-browser render | 24/25 checks (see `docs/DELIVERY.md` for the one timing miss) |
| API end-to-end | 18/19 checks (the one miss was a script expectation, not a product bug) |

Monte Carlo medians (this VM, Linux x86_64, shared ~1.5-CPU cell —
multithreaded speedups are not reproducible here; re-measure on the
Mac): 1M samples 1.0 ms sequential / 7.0 ms 4-thread; 10M 8.0 / 7.0 ms;
50M 37.0 / 16.0 ms; 1B 785 / 608 ms (1.29x). Pi error shrinks with
samples (0.0025 at 1M, 0.000014 at 1B). The distributed leg was not
run — no cluster in this VM — and no distributed numbers are claimed.
Full method and tables: `docs/benchmarking.md`.

## Status and limitations

All five build milestones are complete and verified locally where the
VM allows (see `PROGRESS.md` and `docs/DELIVERY.md`). Honest limits:

- **No live Kubernetes cluster in this VM** (Docker is blocked), so
  cluster creation, image loading, live Job execution, pod
  termination, and job timeout are **unverified — Mac-side**. Jobs
  submitted here fail fast with the real reason
  `kubernetes_unavailable`.
- **`.NET `dotnet test` never completed here** (testhost connection
  timeout). The xUnit tests compile; run them on the Mac. A temporary
  console harness passed 13/13 — that is a harness, not a substitute.
- **Mandelbrot is not implemented** (secondary workload, deferred);
  submissions are rejected by validation with a 400
  (`MANDELBROT is not available yet`); the orchestrator likewise
  rejects any algorithm other than `MONTE_CARLO_PI`.
- **NATS has no authentication configured** (local dev only,
  localhost/ClusterIP-internal). Add user/password + TLS before any
  shared deployment.
- **Prometheus/Grafana and Helm are not implemented** (optional,
  hardware-constrained).
- **CI workflow** (`.github/workflows/ci.yml`) is authored in the repo
  but cannot be pushed by the GitHub connector — add it by hand on
  GitHub.
