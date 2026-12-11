# Telemetry — C# service, SignalR, and live dashboard

The telemetry service is the read-side of ComputeForge: it consumes
lifecycle events from NATS JetStream, builds live per-job
projections, raises alerts, and streams updates to the dashboard
over SignalR. It owns no job records — Django is authoritative for
jobs, tasks, results, and events, and the telemetry service recovers
from Django after a restart.

## Service layout

```
telemetry-service/
  ComputeForge.Api/            ASP.NET Core host, SignalR hub, REST endpoints
  ComputeForge.Core/           Pure domain: events, projections, alerts
  ComputeForge.Infrastructure/ NATS consumer, Django client, broadcasters
  ComputeForge.Tests/          xUnit tests (Core math and projection rules)
```

- **Core** has no I/O: `LifecycleEvent` (contract validation),
  `JobProjection` (event application, progress from sample counts),
  `TelemetryStore` (thread-safe projections + dedup + alerts),
  `AlertEngine` (pure alert rules).
- **Infrastructure** has the I/O: `NatsEventConsumer`
  (BackgroundService), `DjangoClient` (read-only Django API client),
  `DjangoSeedMapper`, `AlertSweepService`.
- **Api** wires it together: `Program.cs` (auth, CORS, DI),
  `TelemetryHub`, `TelemetryEndpoints`, `TelemetryDtos`,
  `TelemetryBroadcaster`.

## Event flow

```
Django --JOB_SUBMITTED (command)--> NATS COMPUTE_JOBS --> Rust orchestrator
Rust --lifecycle/progress events--> NATS COMPUTE_EVENTS --> telemetry consumer
Django --JOB_SUBMITTED/JOB_QUEUED--> Postgres only (never on the events stream)
```

The telemetry consumer is a durable JetStream consumer
(`telemetry-events` on stream `COMPUTE_EVENTS`,
`DeliverPolicy.New`, explicit ack, `MaxDeliver 5`, `AckWait 30s`,
`MaxAckPending 100`). It subscribes to the four event subjects
(`computeforge.events.jobs.lifecycle`,
`computeforge.events.tasks.lifecycle`,
`computeforge.events.tasks.progress`,
`computeforge.events.alerts`).

Processing rules:

- Events are validated against the shared contract
  (`shared-contracts/events/lifecycle-event.schema.json`):
  `schemaVersion` must be 1, `eventType` known, `jobId`/`eventId`
  UUIDs, `source` known. Invalid events are logged and
  acknowledged (poison messages never block the stream).
- Duplicate deliveries (same `eventId`) are ignored — the store
  keeps a bounded set of seen event ids (20,000).
- Terminal states (`COMPLETED`, `FAILED`, `CANCELLED`, `TIMED_OUT`)
  are never overwritten by stale events; late events are recorded
  in the timeline only.
- A handler failure leaves the message unacknowledged for bounded
  redelivery.
- Startup order matters: the consumer is created **before** seeding
  from Django, so no event published after startup is lost.

## Progress, aggregation, and recovery

Overall progress is always `completedSamples / totalSamples` from
real counts — never an average of per-task percentages. The job
total comes from `JOB_SUBMITTED` (`parameters.samples`), from
`TASK_PROGRESS` (`overallTotalSamples`), or from the Django seed.
It is authoritative: once known, the sum of created task samples
never shrinks it (a partially created task set used to inflate
progress — e.g. 125,000/250,000 instead of 125,000/1,000,000 — fixed
and covered by a regression test).

Per-task progress is monotonic (watermarked): a late or duplicate
`TASK_PROGRESS` never moves a task backwards.

Recovery after a restart: the store is in-memory, not durable
storage. On startup the consumer seeds every job from Django
(`GET /api/v1/jobs`, then tasks/events/result per job) using a
dedicated service user. The credentials come from the environment as
`Telemetry__ServiceUserEmail` / `Telemetry__ServiceUserPassword`
(double underscores — that is how ASP.NET Core binds the
`Telemetry:ServiceUserEmail` configuration keys; the earlier
single-underscore names `TELEMETRY_SERVICE_USER_EMAIL` /
`TELEMETRY_SERVICE_USER_PASSWORD` never bound, so seeding silently
never ran until the names were corrected). Seeding
never overwrites live state: task details are filled only when the
task has no live state, status/timestamps only when the projection
is fresh, and seed events are deduplicated by event id. Alerts are
regenerated from the seeded history (deduplicated by source event
id), so a restart does not lose the `JobFailed` alert for an
already-failed job.

Two real seeding bugs were found and fixed during final integration.
First, the environment-variable names above (single underscores never
bound). Second, even with correct names the login failed with HTTP
400 — the response was exactly 207 bytes, the both-fields-required
validation body — although the credentials were correct. The cause:
`PostAsJsonAsync` streams `JsonContent` with `Transfer-Encoding:
chunked`, and Django's dev server (wsgiref) does not decode chunked
request bodies, so Django saw an empty body. `DjangoClient.LoginAsync`
now serializes to a string first and sends `StringContent`, which
sets `Content-Length`. (Gunicorn in the cluster handles chunked
bodies; this is the only POST the service makes to Django.) Verified
after the fix: a job submitted as the service user was restored
after a restart — log `Seeded 1 jobs from Django`,
`/health` `trackedJobs: 1`, and its summary returned real data.

One scoping limit remains: seeding lists jobs through the service
user's own token, so it restores only jobs the service user owns.
Alerts and projections for other users' jobs are lost on a telemetry
restart and return only as new live events flow; the on-demand
per-job enrichment from Django (using the caller's token) still
covers individual job loads.

Two gaps the seed covers, by design:

- Django records `JOB_SUBMITTED`/`JOB_QUEUED` locally and never
  publishes them to the events stream, and a job that fails at
  scheduling never gets `TASK_CREATED` events — so a live-only
  projection would show 0 tasks and 0 samples. REST and hub loads
  enrich the projection from Django whenever it has no tasks or no
  total samples.
- Queued (unadmitted) jobs are still lost if the orchestrator
  crashes (in-memory FIFO queue — known gap from the orchestration
  milestone, durable queue deferred to final integration).

## SignalR hub

`POST /hubs/telemetry` — authorized, job-scoped.

- Authentication: Django-issued JWT in the `Authorization: Bearer`
  header only. Tokens never travel in query parameters or URLs
  (repo rule). The browser client therefore connects with the
  **LongPolling** transport only: its XHR/fetch requests carry the
  header. WebSockets cannot carry a header on the handshake, and
  the SSE transport is EventSource-based, which also cannot send
  headers (the client would put the token in the URL) — both are
  deliberately excluded.
- `SubscribeToJob(jobId)` verifies ownership against Django
  (`GetJobWithAccessAsync`: 404 means unknown or another user's
  job). Unauthorized subscriptions are rejected with a
  `HubException`, never with the other user's events. On success the
  hub sends the current snapshot immediately.
- `UnsubscribeFromJob(jobId)` leaves the group.
- Server events (all carry `jobId`): `JobStatusChanged`,
  `TaskStatusChanged`, `TaskProgressUpdated`, `JobCompleted`,
  `JobFailed`, `JobCancelled`, `AlertCreated`.
- Reconnection is automatic (delays 0s, 2s, 5s, 10s, 30s); on
  reconnect the client re-subscribes to every job group, and the
  REST endpoints provide full state recovery.

## REST API

All per-job endpoints verify ownership with the caller's own JWT
against Django first. Unknown or other users' jobs answer 404
(never 403, matching Django). If Django is unreachable, ownership
cannot be verified and the endpoint fails closed with 503.

| Endpoint | Description |
| --- | --- |
| `GET /health` | `{status, service, checks: {nats}, trackedJobs}` — `degraded` when the NATS consumer is down |
| `GET /api/v1/telemetry/jobs/{jobId}` | Full live projection (tasks, result, progress, failure reason) |
| `GET /api/v1/telemetry/jobs/{jobId}/timeline` | Up to 200 events, newest first |
| `GET /api/v1/telemetry/jobs/{jobId}/summary` | Compact progress/throughput summary |
| `GET /api/v1/telemetry/jobs/{jobId}/alerts` | Alerts for the job |
| `GET /api/v1/telemetry/alerts` | Alerts for the caller's own jobs (up to 100) |
| `GET /api/v1/telemetry/cluster` | Orchestrator health proxy: `kubernetes` (`available`/`unavailable`/`unknown`), NATS state, active/queued jobs; `unknown` with a reason when the orchestrator is unreachable |

Measured resource usage is **never invented**: `measuredCpuMillicores`
and `measuredMemoryMiB` are `null` with the note "No live cluster
metrics available." Requests/limits come from the job record instead.

## Alerts

Generated only from real events and real staleness:

| Type | Trigger | Severity |
| --- | --- | --- |
| `JobFailed` | `JOB_FAILED` | error |
| `JobTimedOut` | `JOB_TIMED_OUT` | error |
| `TaskFailed` | `TASK_FAILED` (attempt 1) | error |
| `WorkerTerminated` | `TASK_FAILED` with pod/container/evicted/OOM hints | error |
| `RetryExhausted` | `TASK_FAILED` at attempt > 1, or `TASK_RETRYING` at max retries | error / warning |
| `ProlongedPending` | Job stuck `QUEUED`/`SCHEDULING` with no update for `Telemetry:ProlongedPendingSeconds` (default 120s) | warning |
| `MissingResult` | Job stuck `AGGREGATING` with no result for the same window | warning |
| `Alert` (or orchestrator type) | `ALERT_CREATED` passthrough | as published |

Deduplication: one alert per source event (by event id), and one
sweep alert per (job, type) episode — a state change re-arms it.

## Configuration

| Setting | Env var | Default |
| --- | --- | --- |
| NATS URL | `Nats__Url` | `nats://localhost:4222` |
| NATS stream / consumer | `Nats__Stream` / `Nats__Consumer` | `COMPUTE_EVENTS` / `telemetry-events` |
| Django base URL | `Django__BaseUrl` | `http://localhost:8000` |
| Orchestrator base URL | `Orchestrator__BaseUrl` | `http://localhost:8081` |
| JWT signing key | `JWT_SECRET_KEY` (or `Jwt__SigningKey`) | **required — service refuses to start without it**; must match Django's signing key |
| Service user | `Telemetry__ServiceUserEmail` / `Telemetry__ServiceUserPassword` | none — seeding is skipped with a warning when unset |
| Prolonged-pending window | `Telemetry__ProlongedPendingSeconds` | `120` |
| Frontend origins (CORS) | `Frontend__Origins__N` | `http://127.0.0.1:3000`, `http://localhost:3000` |

## Frontend

- `lib/telemetry.ts` — REST client (reuses the Django auth/refresh
  flow, telemetry base URL from `NEXT_PUBLIC_TELEMETRY_URL`).
- `lib/signalr.ts` — one shared `HubConnection`, LongPolling only,
  plus a Zustand store for the connection state shown in the top
  bar (`Live connected / connecting / reconnecting / unauthorized /
  failed / idle`).
- `hooks/use-job-telemetry.ts` — REST snapshot + SignalR pushes
  into the same React Query cache; polling stops while SignalR is
  live and resumes as the fallback. No fake progress timers.
- Pages: Overview (state counters as filters, cluster health strip
  from the telemetry cluster endpoint, recent alerts), job detail
  (status line with Live pill, progress hero from real sample
  counts, task cards with live per-task progress, vertical step
  timeline with elapsed time per step, result panel with JSON
  download, per-job alerts, cancel/re-run), Workers (cluster card
  + real worker tasks from recent jobs), Benchmarks (measured
  numbers only — see below), Alerts (severity filters, links to
  jobs).

Benchmarks page numbers (from `docs/compute-engine.md`, native
build medians): 1M 1 ms seq / 2 ms 4T; 10M 7 / 4; 50M 37 / 53;
1B 739 / 616 (1.20x). Multithreaded medians are **not reproducible
on this VM** (shared ~1.5-CPU cell); the Mac re-measurement is the
one that counts. No distributed end-to-end comparison exists yet —
that needs a live cluster, and at 1M–50M samples orchestration
dominates the compute anyway.

## Deployment

- Image: `telemetry-service/Dockerfile` (multi-stage, ASP.NET Core
  10 runtime, `USER app`, port 5000). Multi-arch via the official
  images; build for the target platform. Docker build is Mac-side.
- Kubernetes: `infrastructure/kubernetes/telemetry.yaml`
  (ConfigMap, Secret, Deployment with 1 replica, liveness/readiness
  probes on `/health`, resource requests 250m/128Mi, limits
  500m/256Mi, Service on 5000), registered in
  `infrastructure/kubernetes/kustomization.yaml`.
- Compose: `telemetry` service in
  `infrastructure/docker-compose.yml` (also adds the
  `django-consumer` service, which the local stack needs for the
  pipeline to complete jobs), plus the frontend
  `NEXT_PUBLIC_TELEMETRY_URL` build arg.

**SignalR scale-out limit:** one replica holds connections in
memory. Scaling past one replica needs a backplane (Redis) or
sticky sessions; neither is wired for the MVP. The frontend
recovers from a dropped connection by reconnecting and re-fetching
state, so a replica restart is a brief live-update gap, not data
loss.

## Local run

```sh
# from telemetry-service/
dotnet build ComputeForge.sln -c Release
JWT_SECRET_KEY="<same value Django signs with>" \
TELEMETRY_SERVICE_USER_EMAIL="telemetry@computeforge.local" \
TELEMETRY_SERVICE_USER_PASSWORD="<service user password>" \
dotnet run --project ComputeForge.Api -c Release
# health: http://127.0.0.1:5000/health
```

The telemetry service user must exist in Django (create it via
`manage.py shell` or the admin). Without it, seeding logs a
warning and live events still flow.

## Known VM quirks (this environment only)

- **`.NET loopback + egress proxy.`** In this VM, .NET's default
  socket path for `127.0.0.1` (dual-mode socket, and HttpClient
  honoring the proxy env vars) gets redirected to the egress proxy,
  which rejects it ("other_tcp" denied). Two fixes in this service:
  NATS/Django/orchestrator URLs use `localhost` (resolves to
  `::1`, which connects directly), and the `HttpClient` handlers
  use `UseProxy = false` plus a `ConnectCallback` that dials plain
  IPv4 loopback for `localhost`/`127.0.0.1` hosts. Non-loopback
  hosts connect normally, so Kubernetes service DNS still works.
  The same quirk is the likely cause of the `dotnet test`
  testhost handshake failure (see below).
- **`dotnet test` is UNVERIFIED in this VM.** `vstest.console`
  fails to connect to the testhost after 90s (Test SDK 18.0.2,
  also tried 17.12.0–17.14.1 and 120s/180s/600s timeouts in the
  foundation milestone). The testhost launches and stays alive but
  never connects back; loopback TCP works for other processes, so
  this is specific to the .NET testhost handshake here. The Core
  logic is instead verified by a temporary console harness
  (`/tmp/telemetry-harness`, not committed) that runs the same
  assertions as the xUnit suite plus store-level scenarios: 13/13
  passed (progress from sample counts, throughput, dedup, failure
  alerts, terminal-state protection, sweep dedup, seed-regenerated
  alerts, invalid-event rejection). Run `dotnet test` on the Mac.
- **No live cluster in this VM.** Real jobs fail honestly with
  `kubernetes_unavailable`; the dashboard shows that real failure
  state, never fake progress. Docker image build and live K8s
  execution are Mac-side.
- **VM restart wipes the database.** The PostgreSQL cluster data
  lives under `/var` (ephemeral); after the 2026-12-08 restart the
  database was recreated from scratch (role + database + migrations
  + test users). Services run as nohup and do not survive restarts.
