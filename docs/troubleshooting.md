# Troubleshooting

Real problems encountered during this build, each with symptom,
cause, and fix. These are all observed failures, not hypothetical
ones — the fix listed is the one that was actually applied and
verified (or, where marked UNVERIFIED, the one that still needs a
live run).

## (a) Telemetry Django seeding never ran — two stacked causes

**Symptom.** After a telemetry restart, the service started empty:
no jobs, no tasks, no alerts for already-failed jobs, even though
Django held the authoritative records. The log showed no seeding
activity at all — and no error either. Seeding silently never ran.

**Cause 1 — wrong environment variable names.** The service user
credentials were set as `TELEMETRY_SERVICE_USER_EMAIL` and
`TELEMETRY_SERVICE_USER_PASSWORD` (single underscores). ASP.NET
Core's configuration binder treats `__` (double underscore) as the
hierarchy separator, so it binds `Telemetry:ServiceUserEmail`
only from `Telemetry__ServiceUserEmail`. The single-underscore
names bind to nothing, so `SeedFromDjangoAsync` saw empty
credentials and returned early with a warning that was easy to
miss. The NATS consumer itself worked fine, which made the
silence harder to notice — live events flowed, only the restart
recovery was missing.

**Fix 1.** Renamed in all three places that set them:
`infrastructure/kubernetes/telemetry.yaml`,
`infrastructure/docker-compose.yml`, and `.env.example` — all now
use `Telemetry__ServiceUserEmail` / `Telemetry__ServiceUserPassword`.
The manifests and the example file carry a comment warning not to
rename them back.

**Cause 2 — chunked request bodies rejected by Django's dev
server.** Even with the correct names, login still failed. The
telemetry service's `LoginAsync` used `PostAsJsonAsync`, which
streams the JSON with `Transfer-Encoding: chunked` and no
`Content-Length`. Django's dev server (wsgiref, used by
`runserver`) does not decode chunked request bodies, so Django saw
an empty body and answered HTTP 400 with the both-fields-required
error. The giveaway was the response size: exactly **207 bytes** —
the both-fields-required body, byte for byte — while the
credentials were correct.

**Fix 2.** `DjangoClient.LoginAsync` now serializes the payload to
a string first and sends it as `StringContent`, which sets
`Content-Length`. (`telemetry-service/ComputeForge.Infrastructure/DjangoClient.cs`;
the code comment there records the whole story.) Gunicorn in the
cluster handles chunked bodies, but local development runs
`runserver`, and this is the only POST the service makes to Django.

**Verified after fix.** The log line `Seeded 1 jobs from Django`
appeared, and `trackedJobs` in the telemetry `/health` response
restored to 1. Alerts are regenerated from the seeded history
(deduplicated by source event id), so the already-failed job's
alert came back too.

## (b) Frontend chunk 400 after a rebuild

**Symptom.** After rebuilding the frontend, the browser got HTTP
400s loading JavaScript chunks and the page failed to render.

**Cause.** The old production server (`next start`) was still
running while `.next` was rebuilt underneath it. The running
server's build manifest referenced chunk filenames from the old
build; the rebuilt `.next` contained the new chunk files, so the
old names no longer existed and the requests 400'd. A stale build
manifest serving a fresh output directory.

**Fix.** Restart the frontend server after any rebuild. Do not
rebuild under a running `next start` process. (The Dockerfile
already builds and then starts in the same image, so this only
bites the local dev workflow.)

## (c) .NET loopback connections redirected to the egress proxy

**Symptom.** In this VM, the telemetry service's calls to
`localhost` services (Django on 8000, NATS, the orchestrator)
failed with proxy rejections ("other_tcp" denied), even though
the services were up and reachable by `curl`.

**Cause.** Proxy environment variables are set in this VM, and
.NET's `HttpClient` honors them by default. .NET's default socket
path for `127.0.0.1` (a dual-mode socket) got redirected to the
egress proxy, which rejects loopback traffic. This is a quirk of
this VM's network setup, not a bug in the services.

**Fix.** Two changes in `telemetry-service/ComputeForge.Api/Program.cs`:

1. Service URLs use `localhost` (which resolves to `::1` and
   connects directly) instead of `127.0.0.1`.
2. All `HttpClient` handlers use a `SocketsHttpHandler` with
   `UseProxy = false` plus a `ConnectCallback` that dials a plain
   IPv4 loopback socket for `localhost`/`127.0.0.1` hosts.
   Non-loopback hosts connect normally through the fallback path,
   so Kubernetes service DNS names are unaffected.

The same quirk is the likely cause of the `dotnet test` testhost
failure in (d).

## (d) `dotnet test` never completes in this VM

**Symptom.** `dotnet test` hangs: the testhost process starts and
stays alive, but never connects back to `vstest.console`. The run
ends in a connection timeout (90s by default; also tried 120s,
180s, 600s).

**Cause.** Not pinned down. Tried repeatedly, including Test SDK
17.12.0 → 17.14.1 (and 18.0.2 in a later check). Loopback TCP
works for other processes, so this is specific to the .NET
testhost handshake in this environment — the egress-proxy
redirection in (c) is the leading suspect, but it was never
proven. `dotnet build` passes with 0 errors, so the 5 xUnit tests
compile.

**Status: UNVERIFIED — run on the Mac.** Do not claim the xUnit
suite passes. The Core logic was instead verified by a temporary
console harness (`/tmp/telemetry-harness`, not committed) that runs
the same assertions as the xUnit suite plus store-level scenarios:
**13/13 passed** (progress from sample counts, throughput, dedup,
failure alerts, terminal-state protection, sweep dedup,
seed-regenerated alerts, invalid-event rejection). That harness is
**not** a substitute for `dotnet test` — it is a stopgap, and it
says so in `docs/telemetry.md` and `PROGRESS.md`.

## (e) VM restart wiped the PostgreSQL data

**Symptom.** The VM restarted (~05:40 EST, 2026-12-08). All nohup
services were down, and the PostgreSQL cluster data was gone —
the database, roles, and all job rows.

**Cause.** The PostgreSQL data directory lives under `/var`,
which is ephemeral in this VM and does not survive a restart.
Services run as nohup processes and do not survive restarts
either. NATS JetStream data under `~/nats-data` survived (streams
and 11 messages restored), because home-directory storage is
persistent.

**Fix / recovery.** Recreate from scratch: role + database +
migrations + test users (`day4@computeforge.local`,
`telemetry@computeforge.local`). The apt replay restored `dotnet`
10.0.115 and PostgreSQL 16. All repo code is in git and was
unaffected.

**Lesson.** Anything under `/var` (and `/tmp`, a 512M tmpfs) is
disposable in this VM. Durable state belongs under
`/home/hatch`. On the Mac this does not apply the same way, but
the Kubernetes deployment keeps Postgres and NATS data on PVCs
for the same reason — see `docs/kubernetes.md`.

## (f) Alerts for non-service-user jobs are lost on telemetry restart

**Symptom.** After a telemetry restart, alerts for jobs owned by
ordinary users did not come back, even though alerts for the
service user's own jobs did (see (a)).

**Cause.** The telemetry store is in-memory; alerts are not
durable storage. Restart recovery seeds from Django using the
service-user login, and that user can only read its own jobs —
so regeneration from Django covers only service-user-owned jobs.
Live alerts return as new events flow through the consumer, but
an alert whose source event already passed (and whose job belongs
to someone else) has no way back.

**Status.** Known limitation, not fixed. The honest behaviour is:
restarting telemetry loses historical alerts for other users'
jobs until new events arrive. Fixing it properly means either a
service user with read access to all jobs (a privilege decision,
not a code change) or persisting alerts somewhere durable. Either
is a deliberate design choice for a later pass, not a quick patch.

## (g) Jobs fail fast with `kubernetes_unavailable` when no cluster exists

**Symptom.** A submitted DISTRIBUTED job goes QUEUED → SCHEDULING
→ FAILED, with `failure_reason` like
`kubernetes_unavailable: no kubernetes configuration: ...`.
The dashboard shows the FAILED state honestly.

**Cause.** There is no cluster in this VM (Docker blocked, no
k3d/kind). The orchestrator probes for a cluster at startup
(`KubeHandle::probe`, 5s timeout), finds none, and fails the job
with the real reason instead of hanging or faking progress.

**This is expected and honest, not a bug.** Do not "fix" it by
making the job wait, retry silently, or report success. The
failure is the correct behaviour of a system with no cluster, and
the real reason is recorded on the job for diagnosis.

**What to check instead:**

- Orchestrator health: `GET http://127.0.0.1:8081/health` — the
  `kubernetes` field says `available` or `unavailable` with the
  reason. Locally it should say `unavailable`; on the Mac with a
  cluster it should say `available`.
- The job's `failure_reason` field — it carries the real probe
  error, not a generic message.
- If a cluster *does* exist and jobs still fail this way, check
  `KUBECONFIG` / in-cluster service account, and that the
  orchestrator pod has the `orchestrator` ServiceAccount
  (see `docs/kubernetes.md`, RBAC section).

## Other failures found and fixed during the build

These are recorded in `PROGRESS.md` and the per-area docs; the
short versions are here so they are findable from one place.

- **Pre-commit publish race (data-losing).** Django published
  `JOB_SUBMITTED` inside `transaction.atomic()`, before the job row
  committed. The orchestrator could consume it and emit lifecycle
  events within milliseconds, before the consumer could see the
  row; the consumer then permanently skipped those events as
  "unknown job" and the job stalled in QUEUED forever. Found live:
  two consecutive jobs had their first events skipped. Fixed by
  publishing via `transaction.on_commit` in `create()` and
  `rerun()`; pinned by a regression test proving the publish does
  not happen inside the transaction.
- **Progress denominator shrank with partial task sets.** The
  telemetry projection overwrote the job total with the sum of
  created task samples, so a job with 1 of 4 tasks created reported
  50% instead of 12.5%. Fixed: the authoritative job total (from
  `JOB_SUBMITTED` or the Django seed) is never overwritten; the
  task-sum is only a fallback while the total is unknown. Pinned
  by a regression test.
- **Live projections missed tasks and samples.** Django records
  `JOB_SUBMITTED`/`JOB_QUEUED` locally and never publishes them to
  the events stream, and a job failing at scheduling never gets
  `TASK_CREATED` events — so a live-only projection showed 0 tasks
  and 0 samples. Fixed: REST and hub loads enrich the projection
  from Django whenever it has no tasks or no total samples.
- **SignalR token in URL.** The SSE transport is EventSource-based
  and cannot send headers, so the JS client put the JWT in the URL
  as `access_token=`. Fixed: LongPolling transport only; verified
  no `access_token` appears in any request URL.
- **PostgreSQL connection exhaustion.** The dev server hit
  "remaining connection slots are reserved" at
  `max_connections=20`. Restarted the cluster and raised to 50.
  Root cause not fully pinned down (likely leaked connections from
  test/dev-server churn); watch `pg_stat_activity` if it recurs.
- **C++ progress stream non-monotonic.** Atomic fetch order is not
  lock-acquisition order, so a thread holding a stale completion
  count could report after a newer one. Fixed with a `done >
  reported` watermark guard; the test repeats the scenario 20x.
- **NATS publish inside a running event loop / connect retry
  storm / trailing-slash 301s / register requiring `username` /
  Zustand hydration race / standalone static assets 404** — all
  fixed during the foundation pass; details in `PROGRESS.md`.
