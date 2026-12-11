# Architecture — ComputeForge

ComputeForge is a polyglot, Kubernetes-native distributed computing and
real-time observability platform. A user submits a computational workload
(Monte Carlo Pi estimation) through a Next.js dashboard; Django validates
and persists it; the Rust orchestrator partitions it into parallel tasks
and runs each task as a Kubernetes Job executing a C++ worker; the C#
telemetry service consumes lifecycle events and streams live progress to
the dashboard over SignalR.

No part of this document claims a live cluster run. See
[Known limitations](#known-limitations--unverified) at the end.

## System overview

```mermaid
flowchart TB
    User([User]) --> FE[Next.js frontend<br/>App Router, TypeScript, Tailwind]
    FE -->|REST /api/v1<br/>JWT Bearer| DJ[Django + DRF control plane<br/>PostgreSQL, SimpleJWT]
    FE -->|SignalR /hubs/telemetry<br/>JWT Bearer header, LongPolling| TEL[C# / .NET 10 telemetry service<br/>ASP.NET Core + SignalR]
    DJ -->|publish JOB_SUBMITTED / JOB_CANCEL_REQUESTED| NATS[NATS JetStream<br/>COMPUTE_JOBS, COMPUTE_EVENTS]
    DJ -->|consume lifecycle events<br/>manage.py consume_events| NATS
    NATS -->|commands| ORCH[Rust orchestrator<br/>Tokio + kube-rs + async-nats]
    ORCH -->|publish lifecycle / progress / alerts| NATS
    NATS -->|events| TEL
    TEL -->|REST seed / ownership check<br/>GET /api/v1/jobs| DJ
    ORCH -->|create / watch / delete Jobs<br/>read pods + logs| K8s[Kubernetes API<br/>single-node cluster]
    K8s -->|run| W1[C++ worker pod<br/>task 0]
    K8s -->|run| W2[C++ worker pod<br/>task 1]
    K8s -->|run| Wn[C++ worker pod<br/>task n]
    DJ --> PG[(PostgreSQL 16<br/>authoritative records)]
```

### Component responsibilities

| Component | Language / stack | Owns | Does not own |
| --- | --- | --- | --- |
| Frontend | Next.js 15 (App Router), React, TypeScript, Tailwind, shadcn/ui, Zustand, TanStack Query, Recharts, SignalR JS client | Auth UI, job submission form, dashboard, job detail, live progress display, results viewer, benchmarks and alerts pages | No business logic, no persistence, no execution |
| Control plane | Python 3.12, Django + DRF, PostgreSQL, SimpleJWT, nats-py | User auth, job validation, job/task/result persistence, ownership, cancellation requests, public REST API, outbox | Never talks to Kubernetes; never executes work |
| Orchestrator | Rust, Tokio, kube-rs, async-nats, Serde | Command consumption, partitioning, admission, Kubernetes Job creation, pod monitoring, result parsing, aggregation, lifecycle events, cancellation, reconciliation | Never touches PostgreSQL; never serves user requests |
| Worker | C++20, OpenMP, CMake | Monte Carlo computation, per-thread RNG streams, structured stdout (CONFIG / PROGRESS / RESULT), timing | No NATS, no PostgreSQL, no Kubernetes knowledge |
| Telemetry | C# / .NET 10, ASP.NET Core, SignalR, NATS .NET client | Event consumption, live per-job projections, progress math, alerts, SignalR hub, telemetry REST APIs | No job records of its own; no orchestration |
| Messaging | NATS JetStream | Durable command and event streams | No persistence of application records (streams are transport, not the system of record) |

### Where each piece runs

- **Frontend** — Next.js production server (`node server.js`, standalone
  output) on the host during development; a Deployment in Kubernetes for
  the cluster install.
- **Django API** — gunicorn behind a Deployment in `computeforge-system`,
  plus a separate `django-consumer` process (`manage.py consume_events`)
  that applies lifecycle events. The consumer is a separate process from
  the web server by design.
- **Rust orchestrator** — one Deployment replica in
  `computeforge-system`, with a dedicated ServiceAccount and a
  least-privilege Role scoped to the `computeforge-workers` namespace
  (create/read/watch Jobs, read pods/logs, delete owned Jobs).
- **C++ workers** — one Kubernetes Job per logical task in
  `computeforge-workers`, `restartPolicy: Never`,
  `backoffLimit = maxRetries`, `activeDeadlineSeconds = timeoutSeconds`.
- **Telemetry service** — one Deployment replica in
  `computeforge-system`, port 5000, SignalR hub at `/hubs/telemetry`.
- **PostgreSQL 16 and NATS JetStream** — StatefulSets in
  `computeforge-system` with PersistentVolumeClaims. Neither is exposed
  outside the cluster.

## Job-submission request flow

```mermaid
sequenceDiagram
    actor U as User
    participant FE as Next.js
    participant DJ as Django API
    participant PG as PostgreSQL
    participant N as NATS JetStream
    participant OR as Rust orchestrator
    U->>FE: Submit job (name, algorithm, parameters, execution)
    FE->>DJ: POST /api/v1/jobs (JWT Bearer)
    DJ->>DJ: validate_job_payload: algorithm, samples,<br/>workers, threads, CPU/memory, retries, timeout
    DJ->>PG: BEGIN; create Job + JobTasks (exact partition);<br/>record JOB_SUBMITTED + JOB_QUEUED locally; COMMIT
    DJ->>DJ: transition CREATED → QUEUED (inside the transaction)
    DJ->>N: transaction.on_commit → publish JOB_SUBMITTED<br/>to computeforge.commands.jobs.submit
    Note over DJ,N: Publish happens only AFTER the commit.<br/>Publishing inside the transaction was a real,<br/>data-losing race (see docs/database-design.md).
    DJ-->>FE: 201 Created — job + tasks
    N-->>OR: durable pull consumer delivers JOB_SUBMITTED
    OR->>OR: validate request; cross-check Django's task list<br/>against its own partitioning rule
    OR->>OR: admission (FIFO budgets) → create K8s Jobs
    OR->>N: publish JOB_SCHEDULING → JOB_STARTED → … → JOB_COMPLETED
    N-->>DJ: django-lifecycle consumer applies events to PostgreSQL
    N-->>TEL: telemetry-events consumer updates projections
    TEL-->>FE: SignalR JobStatusChanged / TaskProgressUpdated
```

Key points:

1. **Validation happens twice.** Django validates on submission
   (`api-gateway/apps/jobs/validation.py`); the orchestrator re-validates
   the request against the shared contract before provisioning
   (`orchestrator/src/contracts.rs`, `JobRequest::validate`). Neither
   trusts the other.
2. **Tasks are partitioned by Django at submission time** using the exact
   split (remainder to earliest partitions, per-partition seed
   `base_seed + partition_index`). The orchestrator cross-checks that
   task list against its own identical rule and refuses a mismatch.
   SEQUENTIAL and MULTITHREADED modes always produce exactly one task,
   regardless of the `workers` value the client sent (validation
   requires `workers = 1` for those modes anyway).
3. **The publish is transactional, not fire-and-forget.** The
   `JOB_SUBMITTED` event is published via `transaction.on_commit`, so
   the orchestrator can never see a job the consumer cannot yet read.
   If publishing fails, the event is written to the outbox
   (`outbox_events` table, status PENDING) and retried by the
   `retry_outbox` management command. Jobs are never silently lost on
   publish failure.
4. **Django is the only writer of application records.** The
   orchestrator and telemetry service never write to PostgreSQL.

## NATS event flow

```mermaid
flowchart LR
    DJ[Django API] -->|JOB_SUBMITTED<br/>JOB_CANCEL_REQUESTED| CJ[Stream COMPUTE_JOBS<br/>subjects computeforge.commands.jobs.*]
    CJ --> OR[Rust orchestrator<br/>consumers orchestrator-commands-submit /<br/>orchestrator-commands-cancel]
    OR -->|lifecycle, progress, alerts| CE[Stream COMPUTE_EVENTS<br/>subjects computeforge.events.*]
    CE --> DJC[Django consumer<br/>django-lifecycle]
    CE --> TC[C# telemetry consumer<br/>telemetry-events]
    DJC --> PG[(PostgreSQL<br/>authoritative state)]
    TC --> MEM[(in-memory projections<br/>derived, not durable)]
    TC -->|SignalR| FE[Next.js dashboard]
    DJ -.->|JOB_SUBMITTED / JOB_QUEUED<br/>recorded locally only,<br/>never published| PG
```

Notes:

- There are **two streams and six subjects**; the full contract is in
  `docs/event-contracts.md`.
- Each consumer is **durable and independent** — Django and the telemetry
  service each receive every event they need. There are no competing
  consumers that would steal each other's messages.
- Django records `JOB_SUBMITTED` and `JOB_QUEUED` locally and never
  publishes them to `COMPUTE_EVENTS`. The telemetry service compensates
  by seeding from Django's REST API (see below).
- The worker never touches NATS. It prints newline-delimited JSON to
  stdout; the orchestrator reads pod logs, parses PROGRESS and RESULT
  lines, and publishes normalized events.

## Execution flow inside the orchestrator

```mermaid
flowchart TB
    SUB[Consume JOB_SUBMITTED] --> VAL[Validate + cross-check tasks]
    VAL -->|invalid| FAIL1[Publish JOB_FAILED<br/>ack after durable acceptance]
    VAL --> ADM{Admission: FIFO budgets<br/>max jobs / pods / CPU / memory}
    ADM -->|over budget| QUEUE[Wait in in-memory FIFO queue]
    QUEUE --> ADM
    ADM -->|admitted| CREATE[Create one K8s Job per task<br/>cf-uuid8-tN, idempotent by name]
    CREATE --> SCHED[Publish JOB_SCHEDULING]
    SCHED --> POLL[Poll Jobs every 2s; read pod logs]
    POLL --> PROG[Forward PROGRESS with watermark<br/>publish TASK_PROGRESS]
    POLL -->|pod running| START[Publish JOB_STARTED, TASK_STARTED]
    POLL -->|Job succeeded| RES[Parse + validate RESULT line]
    RES -->|invalid / missing| TFAIL[Task FAILED with real reason]
    RES -->|valid| TCOMP[TASK_COMPLETED]
    TCOMP --> ALL{All tasks accepted?}
    ALL -->|no| POLL
    ALL -->|yes| AGG[Aggregate: sum raw hits + samples<br/>first valid RESULT wins per task]
    AGG --> DONE[Publish JOB_COMPLETED with aggregated result]
    TFAIL --> RETRY{Job retries left?<br/>K8s backoffLimit only}
    RETRY -->|yes| POLL
    RETRY -->|no| FAIL2[Publish JOB_FAILED]
```

- **One authoritative retry mechanism:** the Kubernetes Job's
  `backoffLimit` (= `maxRetries`). The orchestrator never creates a
  second Job for a failed task, and a Job with failed pods but no
  terminal `Failed` condition is still retrying, not failed.
- **Cancellation:** a cancel command deletes Jobs by the
  `computeforge.io/job-id` label and publishes `JOB_CANCELLED`. If
  aggregation already started, completion wins. See
  `docs/orchestration.md`.
- **Reconciliation:** on startup the orchestrator rebuilds tracked jobs
  from cluster Jobs via the `computeforge.io/task-spec` annotation.
  Admitted jobs survive a restart this way; queued (unadmitted) jobs do
  not — see the limitations below.

## Telemetry and recovery

The telemetry service keeps **derived, in-memory projections** — never
authoritative records:

- Progress is always `completedSamples / totalSamples` from real counts,
  never an average of per-task percentages. The job total comes from
  `JOB_SUBMITTED` (`parameters.samples`), from `TASK_PROGRESS`
  (`overallTotalSamples`), or from the Django seed, and once known it is
  never shrunk by a partial task set.
- Per-task progress is watermarked: a late or duplicate `TASK_PROGRESS`
  never moves a task backwards. Terminal states are never overwritten by
  stale events.
- On startup the service seeds every job from Django
  (`GET /api/v1/jobs`, then tasks/events/result per job) using a
  dedicated service user, because Django never publishes
  `JOB_SUBMITTED`/`JOB_QUEUED` to the events stream and a job that
  fails at scheduling never gets `TASK_CREATED` events. Seeding never
  overwrites live state, and alerts are regenerated from the seeded
  history. The consumer is created *before* seeding starts, so no event
  published after startup is lost.
- The frontend combines a REST snapshot with SignalR pushes into one
  React Query cache; polling resumes only as a fallback while SignalR
  is down. There are no fake progress timers.
- Measured CPU/memory usage is never invented: the telemetry API returns
  `null` for measured usage with a note that no live cluster metrics
  are available. Requests/limits come from the job record instead.

## Deployment topology

```mermaid
flowchart TB
    subgraph Cluster["Single-node Kubernetes cluster (k3d / kind) — Mac"]
        subgraph SYS["Namespace: computeforge-system"]
            DJD[Django Deployment<br/>gunicorn + migrate init container]
            DC[Django consumer<br/>manage.py consume_events]
            ORD[Rust orchestrator Deployment<br/>1 replica, health :8081]
            TEL[C# telemetry Deployment<br/>1 replica, :5000]
            PGD[PostgreSQL StatefulSet<br/>PVC]
            NATS[NATS JetStream StatefulSet<br/>PVC]
            FED[Frontend Deployment]
        end
        subgraph WRK["Namespace: computeforge-workers"]
            W1[Worker Job cf-…-t0]
            W2[Worker Job cf-…-t1]
            Wn[Worker Job cf-…-tn]
        end
        ORD -->|kube-rs, least-privilege RBAC| WRK
    end
    User([User / browser]) -->|HTTPS / local routing| FED
    FED --> DJD
    FED --> TEL
```

- **Namespaces:** `computeforge-system` (platform services) and
  `computeforge-workers` (only worker Jobs). The orchestrator's Role is
  restricted to the worker namespace; it has no cluster-admin.
- **Networking:** PostgreSQL and NATS are internal only (ClusterIP,
  never exposed publicly). The frontend reaches Django and telemetry
  over internal service DNS in-cluster, and over localhost ports in
  local development.
- **Probes:** Django, orchestrator (`GET :8081/health`), and telemetry
  (`GET /health`) all expose health endpoints wired to liveness and
  readiness probes.
- **Images:** multi-stage Dockerfiles; the worker image is built on the
  machine that runs it (the C++ build enables `-march=native` by
  default — see `docs/compute-engine.md`).

## Design decisions

1. **Django is authoritative for records.** Jobs, tasks, events, and
   results live in PostgreSQL and are owned by Django. Every other
   service treats Django's records as the truth and recovers from them.
   No service other than Django writes to those tables.
2. **The orchestrator is the only Kubernetes writer.** Django never
   touches the Kubernetes API, the worker never talks to NATS, and the
   telemetry service never creates workloads. One writer means one
   place where cluster state is decided, and the RBAC surface is a
   single narrow Role.
3. **Telemetry projections are derived, never authoritative.** The C#
   service holds in-memory projections rebuilt from events plus a
   Django seed. A telemetry restart loses no application data — it
   re-seeds. It must never be used as the source of truth for a job's
   state or result.
4. **Aggregation sums raw hits/samples, never averages estimates.**
   Pi is computed once, at the end, as
   `4 × Σhits / Σsamples`. Averaging per-worker estimates would be
   wrong whenever partitions differ in size. The first valid RESULT
   per logical task wins; duplicates (retried attempts, replayed log
   lines) are ignored and counted.
5. **Deterministic naming and partitioning.** Workload partitioning is
   an exact split (remainder to earliest partitions, seeds
   `base + index`), and worker Job names are `cf-<uuid8>-t<partition>`.
   Re-delivery of the same job request therefore resolves to the same
   Jobs, which is what makes duplicate handling safe.
6. **At-least-once everywhere, exactly-once nowhere.** NATS delivers
   at-least-once; every consumer deduplicates (`ProcessedEvent` in
   Django, event-ID sets in telemetry, an in-memory registry plus
   idempotent Job creation in the orchestrator). The system never
   claims exactly-once execution.
7. **Bounded everything.** Admission budgets, durable consumers with
   explicit acks and `max_deliver: 5`, bounded progress reporting (one
   line per 5% + final), bounded telemetry dedup set (20,000 event
   IDs), bounded concurrency in the orchestrator. Nothing retries or
   buffers without a limit.
8. **No arbitrary user code.** Users submit only a named algorithm and
   validated parameters. No shell commands, executables, container
   images, or Kubernetes manifests come from users; Job specs are built
   from validated fields only.

## Known limitations — UNVERIFIED / Mac-side

These are honest, current limits. Nothing below has been verified in
this VM, and none of it is claimed to work until it is verified on a
live cluster.

- **No live cluster in this VM.** Docker is blocked here
  (`setns: operation not permitted`), so k3d/kind cannot run. All
  Kubernetes manifests are authored, kustomize-rendered, and
  structurally validated only. Live Job creation, pod execution, log
  reading, real retries, `docker compose up`, and `deploy.sh` are all
  Mac-side. The only live end-to-end evidence is the no-cluster path:
  a real submitted job fails honestly with `kubernetes_unavailable`
  and that real failure propagates through Django and telemetry to the
  dashboard.
- **Single-node Kubernetes only.** The design targets one lightweight
  local cluster. Nothing here demonstrates multi-node scheduling,
  multi-machine scalability, or production-grade high availability.
- **In-memory FIFO queue lost on orchestrator crash.** A job that has
  been acked as registered but not yet admitted disappears if the
  orchestrator dies before admission. Admitted jobs survive via cluster
  reconciliation. A durable queue (persist the queued request, or ack
  only after admission) is deferred.
- **SignalR: 1 replica, no backplane.** The telemetry service holds
  connections in memory. Scaling past one replica needs a Redis
  backplane or sticky sessions; neither is wired. A replica restart is
  a brief live-update gap (the frontend reconnects and re-fetches), not
  data loss.
- **Bounded polling, not watches.** The orchestrator polls Jobs every
  2 seconds. Watches would cut latency and API load; polling was chosen
  for the MVP because it has no reconnection state to get wrong.
- **Mandelbrot is not implemented.** The registry lists it as
  unavailable and submissions for it are rejected. See
  `docs/api-design.md`.
- **`.NET test run is UNVERIFIED in this VM.** `dotnet test` never
  completes here (testhost handshake timeout). The same assertions
  passed 13/13 via a temporary console harness; run `dotnet test` on
  the Mac.
- **The Django consumer's unknown-job skip is permanent.** An event for
  a job that does not exist is recorded as processed and acked. That is
  correct now that Django publishes only after commit, but a future
  producer bug that published early would silently lose events instead
  of failing loudly.
