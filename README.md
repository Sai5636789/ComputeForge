# ComputeForge

A polyglot Kubernetes-native distributed computing and real-time
observability platform. Users submit computational workloads; a Rust
orchestrator partitions them into parallel tasks executed by C++ workers
as Kubernetes Jobs; Django persists authoritative records; a C# telemetry
service streams live progress over SignalR; a Next.js dashboard visualizes
everything.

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

## Quick start (Mac)

```bash
cp .env.example .env        # fill in real values; never commit .env
./scripts/create-cluster.sh # k3d single-node cluster (needs Docker)
./scripts/deploy.sh         # build images, load into k3d, apply manifests
kubectl -n computeforge-system port-forward svc/django 8000:8000
kubectl -n computeforge-system port-forward svc/frontend 3000:3000
```

Local dev without a cluster (Compose):

```bash
docker compose -f infrastructure/docker-compose.yml up --build
```

## Services (local, no cluster)

| Service | Command | Port |
| --- | --- | --- |
| PostgreSQL 16 | `pg_ctlcluster 16 main start` | 5432 |
| NATS JetStream | `~/nats-server -js -sd ~/nats-data -p 4222` | 4222 |
| Django API | `cd api-gateway && .venv/bin/python manage.py runserver 127.0.0.1:8000` | 8000 |
| Frontend | `cd frontend/.next/standalone && node server.js` (after `npm run build`; copy `.next/static` into `.next/standalone/.next/static` first) | 3000 |

Services started as nohup processes in this VM do **not** survive a
restart — check and restart each one.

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
- `scripts/` — `create-cluster.sh`, `deploy.sh`

## Workflow contract

Job states: CREATED, QUEUED, SCHEDULING, RUNNING, AGGREGATING, COMPLETED,
FAILED, CANCELLING, CANCELLED, TIMED_OUT. Task states: PENDING, SUBMITTED,
RUNNING, SUCCEEDED, FAILED, RETRYING, CANCELLED. Terminal states are never
overwritten by stale events; repeated events are idempotent. Exactly-once
execution is not claimed.

Job ownership is enforced everywhere: cross-user access answers 404,
never 403. Auth tokens travel only in the `Authorization: Bearer` header.

## Status

Foundation milestone is complete and verified locally (see `PROGRESS.md`
for the verification record). A live Kubernetes cluster, Docker Compose
run, and the .NET test run are still unverified in this VM — they are for
the Mac.
