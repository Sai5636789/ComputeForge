# AGENTS.md — ComputeForge engineering instructions

Read this before modifying anything in this repository. These rules are
persistent; they outlive any single work session.

## Project

**ComputeForge** — a polyglot Kubernetes-native distributed computing and
real-time observability platform. Users submit computational workloads,
the Rust orchestrator partitions them into parallel tasks executed by C++
workers as Kubernetes Jobs, Django persists authoritative records, the
C# telemetry service streams live progress over SignalR, and the Next.js
dashboard visualizes everything.

Stack: Next.js 15 + React + TypeScript + Tailwind + shadcn/ui, Django +
DRF + PostgreSQL + JWT, Rust + Tokio + kube-rs + async-nats, C++20 +
OpenMP + CMake, C# + .NET 10 + ASP.NET Core + SignalR, NATS JetStream,
Kubernetes (k3d/kind), Docker. No AWS, no paid APIs, local run on an
Apple Silicon Mac. Local git only until Sai says otherwise; pushes go
one day at a time, only on his word.

## Stack and versions (pinned — verify compatibility before changing)

- Node 24, Next.js 15.5.x (App Router), React 19, TypeScript 5.9
- Tailwind CSS v4 — wired through `@tailwindcss/postcss` in
  `frontend/postcss.config.mjs`. Do NOT remove that file: without it the
  build emits zero utility classes and the UI renders unstyled. Verify
  after any CSS/config change that the built CSS contains utilities
  (e.g. `.flex{`).
- Zustand 5, TanStack Query 5, Recharts, lucide-react,
  @microsoft/signalr
- shadcn/ui-style components in `frontend/components/ui/` (hand-written,
  Radix-based; the interactive shadcn CLI is not used)
- Python 3.12, Django 5.x, Django REST Framework, djangorestframework-
  simplejwt, psycopg[binary], nats-py, Pytest + pytest-django
- Rust (stable), Tokio, kube-rs, async-nats, Serde, tracing
- C++20, OpenMP, CMake 3.28+, GoogleTest or CTest
- .NET 10 LTS, ASP.NET Core, SignalR, official NATS .NET client, xUnit
- PostgreSQL 16, NATS Server with JetStream

## Layout

- `frontend/` — Next.js app (`app/`, `components/`, `features/`, `hooks/`,
  `lib/`, `stores/`, `types/`). Editor/dashboard state in Zustand
  (`stores/`); API client in `lib/api.ts`.
- `api-gateway/` — Django project (`config/`, `apps/`), `tests/`.
- `orchestrator/` — Rust service (`src/`, `tests/`).
- `compute-engine/` — C++ worker (`include/`, `src/`, `tests/`).
- `telemetry-service/` — .NET solution (`ComputeForge.Api/`,
  `ComputeForge.Core/`, `ComputeForge.Infrastructure/`,
  `ComputeForge.Tests/`).
- `shared-contracts/` — JSON Schemas for events, job requests, and
  results. They are the contract between Python, Rust, C#, C++, and
  TypeScript: shapes must not change without updating them, and every
  service validates at its boundary.
- `infrastructure/kubernetes/` — namespaces, deployments, services,
  jobs, rbac, configmaps, secrets, storage manifests.
- `scripts/`, `benchmarks/`, `examples/`, `tests/e2e/`, `docs/`.

## Design system — first-class, from the foundation

Design quality is a requirement, not polish. The product must look like
a premium infrastructure tool (Grafana / Kubernetes Dashboard / Linear
level) from the first screen.

- **Theme:** dark charcoal only, grounded in the research at
  `~/workspace/goals/computeforge-in-5-days/docs/DESIGN_REFERENCES.md`
  (Grafana/Linear/Vercel patterns; tokens below are the proposed
  synthesis from that file — the starting point, kept consistent
  across all pages). Canvas `#111217`, surface `#181b1f`, raised
  surface `#202226`, hover `#2a2d33`, hairline border `#2c3235`,
  strong border `#3f3f46`. Text `#ededed`, secondary `#a1a1aa`,
  muted `#8e8e9a`, faint `#71717a`. Accents: blue `#5794f2` (hover
  `#6ea3f5`) and cyan `#22d3ee`, used sparingly for primary actions,
  links, active nav, and live progress. Status hues, one per state,
  always paired with a label/icon, never color alone: success
  `#73bf69`, running `#38bdf8`, queued `#a1a1aa`, warning `#fbbf24`,
  error `#f2495c`, cancelled `#71717a`, each with a 12%-opacity
  tinted background. No excessive gradients, no generic dashboard
  templates, no default unstyled scaffolding. No shadows on panels —
  borders do the separating; one overlay shadow
  (`0 8px 24px rgba(0,0,0,0.5)`) only for modals/dropdowns.
- **Typography:** Inter (400/500/600) for UI, JetBrains Mono
  (400/500) for job IDs, pod names, hashes, logs, JSON. Page title
  20px/600, section 14px/600, body 14px, table 13px, caption 12px,
  stat numbers 24–28px/600 with tabular numerals. Letter-spacing
  `-0.01em` on body text, `-0.022em` on display sizes.
- **Layout:** shared shell on every page — 240px left sidebar,
  48px top bar (breadcrumb + API/SignalR/Kubernetes status pills +
  user menu), bottom status bar (12px muted, live connection state).
  Page padding 24px, card gap 16px, section gap 24px, radius 6px
  buttons/inputs, 8px panels, 999px badges. Tables: 13px rows,
  36–40px row height, row hover, mono IDs, right-aligned numerics.
- **Page patterns (from the research):** Overview leads with state
  counters (RUNNING / QUEUED / SUCCEEDED / FAILED, clickable
  filters), then a cluster health strip (used vs requested vs limit
  as three numbers), live execution panel, recent jobs table, alerts
  strip. Job submission is a split form (60%) + live preview (40%)
  showing the exact task partition and resource summary. Job detail
  follows Vercel's deployment page: status line, progress hero,
  task cards, vertical step timeline with elapsed time per step,
  then result panel and event log.
- **Tokens:** all colors, spacing, radii, and type scale live in
  `frontend/app/globals.css` as Tailwind v4 `@theme` tokens. Never
  hardcode hex colors in components — use the tokens.
- **Components:** build on `frontend/components/ui/` (Button, Input,
  Label, Card, Badge, Table, Select, Dialog, Skeleton, Alert). Every
  page uses these; no raw unstyled controls.
- **States:** every page has intentional loading (skeleton), empty, and
  error states. Nothing renders a blank page or an endless spinner.
- **Typography:** compact, single font stack, clear hierarchy —
  page title 20px semibold, section 14px semibold, body 13-14px,
  tabular numbers for metrics.
- **Verification:** every frontend change is verified in a real browser
  render (screenshot + console + main flows), never build alone. A
  passing `next build` does not prove the UI works.

## Rules

- **Verify before claiming.** Run the build and tests after each chunk.
  Never claim a feature works until it has been exercised. Never
  fabricate test counts, results, benchmarks, logs, or resource metrics.
  Never silently skip a failing test.
- **Frontend verification.** Verify frontend changes by rendering the
  app in a real browser (screenshot + console + main flows), never
  build/tests alone.
- **No placeholders, no fake features.** No simulated execution, no
  hardcoded responses as substitutes for functional features, no fake
  metrics. Unfinished controls are visibly DISABLED with an explanation,
  never presented as functional. Seed/demo data is fine and must be
  labeled as seed data.
- **Feature-based commits only — never "Day N" labels** in commits,
  branch names, repo files, or updates. Feature branch → PR → merge to
  main on GitHub; no fake history.
- **No approval language.** Never write "on Sai's approval", "Sai
  approved", or similar in commits, files, issues, PRs, or comments.
  The code must read as written by Sai himself.
- **Workflow contract.** The job model and event contracts live in
  `shared-contracts/`. Job states: CREATED, QUEUED, SCHEDULING, RUNNING,
  AGGREGATING, COMPLETED, FAILED, CANCELLING, CANCELLED, TIMED_OUT.
  Task states: PENDING, SUBMITTED, RUNNING, SUCCEEDED, FAILED, RETRYING,
  CANCELLED. Terminal states are never overwritten by stale events;
  repeated events are idempotent. Do NOT claim exactly-once execution.
- **Secrets.** Never hardcode secrets. Config comes from environment
  variables (see `.env.example`). Never log credentials or tokens.
  Auth tokens travel only in the `Authorization: Bearer` header —
  never in query parameters or URLs.
- **Job ownership.** Every job, task, result, and event is owner-scoped.
  Cross-user access answers 404, never 403.
- **Validation.** All user input is validated server-side: sample
  counts, worker counts, thread counts, resource requests/limits, and
  timeouts have enforced maxima. No arbitrary commands, executables,
  container images, or Kubernetes manifests from users.
- **Bounded concurrency.** Execution managers, consumers, and publishers
  are bounded; retries are bounded; event streams use durable consumers
  with explicit acks.
- **No Redis, Kafka, or extra services** unless a demonstrated
  requirement justifies them. NATS JetStream is the event backbone.
- **Do not fake AI responses or execution results.** Execution states in
  the UI must originate from actual backend execution.

## Commands

- Django: `cd api-gateway && .venv/bin/python manage.py runserver
  127.0.0.1:8000` / `.venv/bin/pytest -q` (venv at `api-gateway/.venv`)
- Frontend: `cd frontend && npm run build` / `npm run lint` /
  `PORT=3000 npm start` (production) or `npm run dev`
- Rust: `cd orchestrator && cargo test` / `cargo run`
- C++: `cd compute-engine && cmake -S . -B build && cmake --build build
  && ctest --test-dir build`
- C#: `cd telemetry-service && dotnet test` / `dotnet run --project
  ComputeForge.Api`
- NATS: `~/nats-server -js -sd ~/nats-data -p 4222`
- PostgreSQL (this VM): `~/pg/bin/pg_ctl -D ~/pg-data -l ~/pg-data/log
  start` (installed user-local; see PROGRESS.md)
- Full stack (Mac): `docker compose -f infrastructure/docker-compose.yml
  up --build` once the local cluster path is documented; Kubernetes via
  `./scripts/create-cluster.sh` + `./scripts/deploy.sh`

## Known environment limits

- This VM is Linux x86_64, Ubuntu 24.04, 8 GB RAM. Docker is not
  installed and cannot run here (`setns: operation not permitted`), so
  k3d/kind cannot create a local cluster in this VM. Kubernetes
  manifests are authored and YAML-validated here; live cluster
  verification happens on Sai's Apple Silicon Mac.
- The Mac target is ARM64 (Apple Silicon). Docker images must be built
  for ARM64; do not use x86 emulation unless unavoidable.
- Services run as nohup processes in this VM and do NOT survive a
  restart — check and restart each (PostgreSQL 5432, NATS 4222, Django
  :8000, frontend :3000).
- `/tmp` is a 512M tmpfs — keep caches and build artifacts under
  `/home/hatch` (npm/pip/cargo caches default there already).
