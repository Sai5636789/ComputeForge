# ComputeForge — Progress

## Environment verification (2026-12-07 → 2026-12-08)

Host: Linux x86_64, Ubuntu 24.04.5 LTS, 4 vCPU, 8 GB RAM (tight —
MemAvailable was ~320 MB at one point; swap active).
Target: Apple Silicon MacBook Air, 8 GB RAM (ARM64).

| Tool | Version here | Status |
| --- | --- | --- |
| Python | 3.12.3 | present |
| Node.js / npm | 24.22.1 / 10.9.4 | present |
| C++ compiler (g++) | 13.3.0 | present |
| CMake | 3.28.3 | present |
| Docker | not installed | BLOCKED — `setns: operation not permitted`; cannot run in this VM |
| kubectl | 1.33.2 (`~/bin/kubectl`) | present (client only; no cluster to talk to) |
| k3d / kind | not installed | cannot run without Docker |
| Rust / Cargo | 1.100.1 (rustup, `~/.cargo/bin`) | present |
| .NET SDK | 10.0.115 (Microsoft packages) | present |
| PostgreSQL | 16.16 (apt) | running; `max_connections` raised 20 → 50 after a connection-exhaustion incident (see below) |
| NATS server | 2.15.3 (official binary, `~/nats-server`) | running with JetStream on 4222 |
| Next.js | 15.5.29 (patched for CVE-2025-66478) | present |

Local Kubernetes cluster: **not possible in this VM** (no Docker).
Manifests are authored, kustomize-rendered, and structurally validated
here; live cluster runs are for Sai's Mac. All other services run as
nohup processes and do NOT survive a VM restart.

Notes:
- `/etc/apt/sources.list.d/ubuntu.sources` was switched to
  azure.archive.ubuntu.com only (backup `ubuntu.sources.bak`); the
  default mirror was stuck retrying for 6+ minutes.
- PostgreSQL connection exhaustion (2026-12-08 ~04:30): the dev server
  hit "remaining connection slots are reserved" at max_connections=20.
  Restarted the cluster and raised to 50. Root cause not fully pinned
  down (likely leaked connections from test/dev-server churn); watch
  `pg_stat_activity` if it recurs.

## Foundation milestone — COMPLETE and verified (2026-12-08)

### What was built
- Django + DRF control plane: UUID user model (email login), JWT
  register/login/refresh, owner-scoped jobs with explicit state machines,
  exact task partitioning (remainder to earliest partitions, per-partition
  seeds = base+index), server-side validation of samples/workers/threads/
  CPU/memory/timeout, error envelope, structured logging, `/health`
  (DB + NATS checks), outbox for failed NATS publications with
  `retry_outbox` command, `dashboard/stats` endpoint.
- NATS JetStream: `COMPUTE_JOBS` (commands) and `COMPUTE_EVENTS`
  streams; Django publishes real JOB_SUBMITTED requests; verified
  consumable by a real NATS client.
- Rust orchestrator skeleton: connects to NATS, looks up the jobs
  stream, partitioning module with unit tests matching the spec example
  (10,000,003/4 → 2,500,001 ×3 + 2,500,000).
- C++ worker skeleton: CLI config parsing + validation, JSON CONFIG
  output, CTest.
- .NET telemetry service skeleton: ASP.NET Core API + SignalR-ready
  (SignalR ships in the shared framework; the standalone package
  reference was wrong and removed), `JobTelemetry` math (progress from
  real sample counts), xUnit tests.
- Next.js frontend on the research-grounded design system (tokens
  `#111217`/`#181b1f`/`#5794f2`/`#22d3ee`, Inter + JetBrains Mono):
  login, register, overview (state counters as clickable filters +
  cluster health + recent jobs), job submission (split form + live
  partition preview + resource summary), job list (status filter +
  search), job detail (status line, progress hero, task cards, event
  timeline, result panel, cancel/re-run).
- Kubernetes manifests (17 resources): namespaces
  `computeforge-system` + `computeforge-workers`; StatefulSets for
  PostgreSQL + NATS (PVCs, probes); Deployments for Django (migrate init
  container, gunicorn, probes), orchestrator (narrow RBAC: Jobs/Pods in
  the worker namespace only), frontend; Services, ConfigMaps, Secrets;
  kustomization. Dockerfiles for Django + frontend (multi-stage,
  standalone output), `docker-compose.yml`, `create-cluster.sh`,
  `deploy.sh`.

### Verification results (real counts)
- Django pytest: **26 passed, 0 failed** (21.27s).
- Rust `cargo test`: **4 passed, 0 failed**; `cargo build --release` OK.
- C++ `ctest`: **1/1 passed** (see background job result).
- .NET `dotnet test`: **UNVERIFIED in this VM** — the testhost process
  starts but never connects back to vstest.console, even with a 600s
  connection timeout (tried Test SDK 17.12.0 → 17.14.1, and confirmed
  the testhost stays alive with no socket connection). `dotnet build`
  passes with 0 errors, so the 3 xUnit tests compile. Suspected
  environment cause (severely constrained VM); needs a run on the Mac.
- Frontend `next build`: passes (15.5.29).
- Real-browser render (Chromium, Playwright): **13/13 checks passed** —
  register → overview → submit a job (1,000,003 samples / 4 workers,
  exact split 250001/250001/250001/250000 verified in the preview) →
  job detail (QUEUED, 4 tasks) → job list → logout/login; 0 console
  errors, 0 failed requests. Screenshots in
  `~/playwright-check/shots-computeforge-day1/`.
- PostgreSQL persistence verified by direct SQL: job row (QUEUED),
  4 tasks (exact partition + seeds), 2 events (JOB_SUBMITTED seq 0,
  JOB_QUEUED seq 1).
- JetStream verified by a real NATS client: JOB_SUBMITTED for the
  submitted job read back from the `COMPUTE_JOBS` stream with the exact
  task list.
- Manifests: `kubectl kustomize` renders 17 resources cleanly;
  structural check (apiVersion/kind, selectors, containers, resources,
  ports, RBAC rules) passes. Server-side validation needs a live
  cluster (Mac).

### Bugs found and fixed during verification
1. Trailing-slash 301s from DRF DefaultRouter — router now uses
   `trailing_slash=False` (matches the spec's URLs).
2. NATS publish inside a running event loop (`asyncio.run` in the
   test) — test now awaits `_publish` directly; durable consumer
   uses `deliver_policy="new"` so old stream messages are not replayed.
3. NATS connect retry storm: a dead NATS made job submission hang
   ~120s. Connect is now bounded (`connect_timeout=2`,
   `max_reconnect_attempts=2`) — outbox fallback now takes ~2s.
4. Register required `username` (vestigial AbstractUser column) —
   serializer now derives it from the email; new test locks the
   contract (name + email + password only).
5. Algorithms endpoint returns `{"algorithms": [...]}` — frontend
   now reads that key (was reading `results`).
6. Job submission validation requires CPU/memory request+limit and
   maxRetries — the form now sends them (250/500m, 128/256 MiB,
   retries 2) with editable inputs.
7. Zustand persist + SSR hydration race: the auth guard redirected
   every full page load to /login because the selector returned the
   server snapshot on first render. The guard now waits for hydration
   to finish before deciding. Also made the persist storage SSR-safe
   (no-op Storage on the server so `api.persist` exists during
   prerender).
8. Standalone frontend server 404'd all static assets — `.next/static`
   must be copied into `.next/standalone/.next/static` when running
   `node server.js` directly (the Dockerfile already does this).
9. Rust: `async-nats` 0.39 has no `jetstream` feature (merged into
   default) and `Stream.name`/`Stream.info` are private — use
   `stream.cached_info().config.name`.
10. .NET: `Microsoft.AspNetCore.SignalR` 10.0.0 does not exist as a
    package (SignalR is in the shared framework) — reference removed;
    xUnit tests were missing `using Xunit;`.
11. PostgreSQL connection exhaustion — see environment notes above.

## Computation engine milestone — COMPLETE and verified (2026-12-08)

### What was built
- Real C++20 Monte Carlo worker (`compute-engine/`): splitmix64 RNG with
  independent per-thread streams (`seed + golden_ratio * (i+1)`), exact
  sample partitioning across threads (remainder to earliest threads),
  OpenMP reduction, monotonic-clock timing, RAII/no raw owning pointers.
  Sequential, multithreaded, and distributed modes share one code path;
  mode is provenance in the RESULT record.
- Structured stdout: CONFIG line, bounded PROGRESS lines (at most one per
  5% + final 100%, monotonic, ends at exactly the total), one RESULT line
  with all fields the task-result contract requires (plus mode/workerId;
  `attempt` is the orchestrator's to add). Every stdout line verified to
  parse as JSON. Diagnostics to stderr; exit 2 on invalid arguments,
  1 on other failures.
- CLI validation aligned with Django caps (samples ≤ 1e9, threads ≤ 16);
  rejects non-numeric/negative seeds and samples (incl. the `stoull`
  wrap-around for "-1"), zero threads, SEQUENTIAL with threads > 1,
  samples above the limit. Error messages are descriptive (raw
  `stoull`/`stoi` messages wrapped).
- `COMPUTE_WORKER_NATIVE_ARCH` CMake option (default ON): `-march=native`
  is worth ~5x on the splitmix64 hot loop here (10M sequential ~36 ms
  portable vs ~7 ms native, verified with a standalone variant test —
  the worker's chunked/OpenMP structure adds <1 ms). Safe here because
  the image is built on the machine that runs it; disable for a portable
  binary. Dockerfile already runs `ctest` in its build stage.
- Example Kubernetes Jobs (`infrastructure/kubernetes/jobs/`):
  sequential (1M, seed 42) and multithreaded (10M, seed 43 = base +
  partition 1). `restartPolicy: Never`, `backoffLimit: 2`,
  `activeDeadlineSeconds: 300`, non-root + seccomp + dropped caps +
  read-only rootfs, CPU limits scaled with threads (1000m for 1 thread,
  2000m for 4). Kustomize renders both; structural checks pass.
- Benchmark harness `benchmarks/monte-carlo-local.sh` + raw RESULT
  records (`benchmarks/monte-carlo-local-results.ndjson` native,
  `benchmarks/monte-carlo-portable-results.ndjson` portable).

### Verification results (real counts)
- C++ `ctest`: **2/2 passed** (`config_tests`, `monte_carlo_tests`),
  repeated 4x consecutively after the final fix.
- Live runs: sequential and multithreaded at 1M/10M/50M/1B samples;
  Pi accurate in all runs (abs error < 0.0025 at 1M, < 0.00005 at 1B).
- Invalid inputs verified by hand: 6 cases, all exit 2 with a
  descriptive stderr message.
- Benchmark medians, native build: 1M seq 1 ms / 4T 2 ms; 10M 7 / 4 ms;
  50M 37 / 53 ms; 1B 739 / 616 ms (speedup 1.20x at 1B). Sequential
  numbers are stable; multithreaded medians are NOT reproducible on
  this VM (50M 4T trials ranged 15–75 ms) — the cell is a shared
  ~1.5-CPU quota, so 4 threads contend for ~1.5 cores and the 1.2x at
  1B sits just under that 1.5x ceiling. Mac measurement is the one
  that counts. Full analysis in `docs/compute-engine.md`.

### Bugs found and fixed during verification
1. Progress stream could go non-monotonic: fetch_add order is not
   lock-acquisition order, so a thread holding a stale completion count
   could report after a newer one. Fixed with a `done > reported`
   watermark guard; the test now repeats the progress scenario 20x.
2. Raw `stoull`/`stoi` exception messages (`error: stoull`) leaked to
   stderr for non-numeric input — now wrapped in descriptive messages.
3. Duration truncated to whole ms, so sub-ms tasks reported 0 ms —
   now rounded (1 ms minimum for a completed task).

## Orchestration milestone — COMPLETE and verified (2026-12-08)

### What was built
- Rust orchestrator (`orchestrator/src/`, Tokio + kube-rs + async-nats):
  `contracts` (serde types mirroring `shared-contracts/`, request
  validation, task-list cross-check against the Rust partitioning rule,
  result validation), `naming` (deterministic `cf-<uuid8>-t<partition>`
  Job names, labels, `task-spec` annotation), `admission` (FIFO,
  max concurrent jobs / active pods / CPU / memory, per-job worker
  cap), `aggregation` (sums raw hits/samples, never averages; first
  valid RESULT wins, duplicates ignored + counted; refuses incomplete
  or mismatched totals), `k8s` (pure Job-spec builder matching the
  example manifests, `interpret_job_status`, `KubeHandle::probe`),
  `events` (`EventPublisher` to `COMPUTE_EVENTS`, `Nats-Msg-Id` dedup,
  per-job monotonic sequence), `monitor` (per-job state machine:
  SCHEDULING → create Jobs idempotently → STARTED → poll loop with
  progress watermark → RESULT parse + validate → AGGREGATING →
  COMPLETED; no cluster → FAILED `kubernetes_unavailable`), `engine`
  (durable pull consumers for submit/cancel, registry dedup, ack only
  after durable acceptance, FIFO drain, startup reconciliation from
  cluster Jobs), `health` (hand-rolled `GET /health` on 8081),
  `main` (tracing JSON, cluster probe first, graceful shutdown).
- One authoritative retry mechanism: the K8s Job `backoffLimit`. Rust
  never creates a second Job for a failed task; a Job with failed pods
  but no terminal Failed condition is still retrying, not failed.
- Cancellation: consume cancel commands, delete Jobs by the
  `computeforge.io/job-id` label only, publish `JOB_CANCELLED`;
  completion wins over cancellation once aggregation has started.
- Django lifecycle consumer (`apps/jobs/lifecycle.py`,
  `manage.py consume_events`): durable pull consumer `django-lifecycle`
  on `COMPUTE_EVENTS`; `ProcessedEvent` dedup (replays → "duplicate");
  legal transitions only (illegal/stale → "skipped", recorded, never
  overwrites terminal states); `JOB_COMPLETED` stores `JobResult`
  idempotently; `JOB_CANCELLED` routes through CANCELLING; ack only
  after applied/recorded; reconnect loop with backoff.
- Deployment (`infrastructure/kubernetes/orchestrator.yaml`):
  Deployment + dedicated ServiceAccount + least-privilege Role
  (Jobs create/read/watch, pods/logs read, delete owned Jobs, worker
  namespace only), health probes on 8081, env for the new admission
  budgets. Kustomize renders 17 resources; orchestrator probes + env
  verified in the rendered output.
- Rust image: `orchestrator/Dockerfile` (multi-stage, `cargo build
  --release --locked`).

### Verification results (real counts)
- Rust `cargo test`: **35 passed, 0 failed** (partitioning property
  tests incl. exact totals, seeds, no loss/duplication, agreement with
  Django's rule; aggregation tests incl. duplicate attempts excluded;
  admission budget tests; Job-spec builder tests; log RESULT
  extraction tests incl. malformed-line tolerance and missing-RESULT
  errors). `cargo build --release` clean, zero warnings.
- Django pytest: **36 passed** (9 new consumer tests + ordering
  regression test + full existing suite).
- C++ `ctest`: **2/2 passed** (unchanged since the engine milestone).
- Live integration, real NATS + real Django, no cluster: submitted a
  real DISTRIBUTED job (1M samples, 4 workers) via the API → the
  orchestrator consumed it, published `JOB_SCHEDULING` then
  `JOB_FAILED` (`kubernetes_unavailable: no kubernetes configuration:
  ...`), the consumer applied both, and the job ended FAILED with the
  real reason recorded. Re-delivered the identical `JOB_SUBMITTED`
  with a fresh Msg-Id: the orchestrator logged the duplicate and
  published no second `JOB_FAILED`; Django still had exactly 4 events.
  A cancel for an unknown job: orchestrator deleted by label and
  published `JOB_CANCELLED`; the consumer skipped it (unknown job).
  The round trip was re-run after the final binary rebuild and the
  publish-ordering fix, and passed again.

### Bugs found and fixed during verification
1. **Pre-commit publish race (real, data-losing).** Django published
   `JOB_SUBMITTED` inside `transaction.atomic()`, before the job row
   committed. The orchestrator could consume it and emit lifecycle
   events within milliseconds, before the consumer could see the row;
   the consumer then permanently skipped those events as "unknown job"
   and the job stalled in QUEUED forever. Found live: two consecutive
   jobs had their first events skipped (`created_at` 23–71 ms before
   the consumer's lookup, while the transaction was still open).
   Fixed by publishing via `transaction.on_commit` in `create()` and
   `rerun()`; pinned by a regression test proving the publish does not
   happen inside the transaction. The one stuck job was repaired to
   FAILED with its real reason.
2. **Missing `RUNNING → CANCELLED` route.** The consumer's
   `JOB_CANCELLED` handler tried a direct transition the state machine
   forbids; it now routes through CANCELLING. Caught by the new
   consumer test.
3. **`extract_result_from_log` refactor clobbered a function
   signature** (leftover parameter list); caught immediately by
   `cargo test` failing to compile, fixed before any run.

## Milestones

- Foundation (Django + Kubernetes + NATS + frontend shell): **complete**.
- Computation engine (C++ Monte Carlo worker): **complete**.
- Orchestration (Rust + K8s Jobs + C++ workers): **complete**.
- Telemetry (SignalR live progress): not started.
- Frontend polish + benchmarks: not started.
- Final integration + delivery: not started.

## Known limitations / unverified (for the Mac)
- No live Kubernetes cluster in this VM — manifests, Dockerfiles, and
  Compose file are authored and YAML-validated only.
- No live Kubernetes Job creation/execution by the Rust orchestrator:
  the Job-spec builder, monitor state machine, RESULT parsing, and
  aggregation are unit-tested with a fake client and fake logs only.
  Live Job runs, real retries, and pod-log reading are Mac-side.
- Queued (unadmitted) jobs are lost if the orchestrator crashes: the
  FIFO queue is in-memory. Admitted jobs survive via cluster
  reconciliation. A durable queue is deferred to final integration.
- The Django consumer's unknown-job skip is permanent (recorded as
  processed, acked). Correct now that Django publishes only after
  commit, but a future early-publishing producer would silently lose
  events.
- `docker compose up` never ran here (no Docker).
- The C++ worker Docker image has never been built (no Docker); the
  Dockerfile is authored and runs `ctest` in its build stage.
- No live Kubernetes Job run of the C++ worker: example Job manifests
  are kustomize-rendered and structurally checked only.
- C++ multithreaded speedups measured here are capped by this VM's
  shared ~1.5-CPU cell and are not representative of the Mac; the
  final benchmark pass must re-measure there.
- Mandelbrot rendering is not implemented (secondary workload,
  deferred — see `docs/compute-engine.md`).
- .NET `dotnet test` never completed here (testhost connection timeout).
- The 3 .NET xUnit tests compile but have not executed.
- k3d/kind cluster creation + `deploy.sh` never ran (no Docker).
- Frontend `next dev` not used for verification; production
  standalone server was verified instead.
