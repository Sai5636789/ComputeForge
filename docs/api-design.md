# API design — ComputeForge REST API

Base URL (local development): `http://127.0.0.1:8000`. All API paths are
under `/api/v1`, except the health probe at `GET /health`. There are no
trailing slashes on any route — the router is configured with
`trailing_slash=False`, and a trailing slash returns a redirect or 404
rather than the resource.

Source of truth for this document: `api-gateway/config/settings.py`,
`api-gateway/config/urls.py`, `api-gateway/apps/accounts/`,
`api-gateway/apps/jobs/`, `api-gateway/apps/results/`,
`api-gateway/apps/workloads/`, `api-gateway/apps/common/`.

## Authentication

JWT via `djangorestframework-simplejwt`. Every endpoint except
`POST /api/v1/auth/register`, `POST /api/v1/auth/login`,
`POST /api/v1/auth/refresh`, and `GET /health` requires authentication.

- **Header:** `Authorization: Bearer <access_token>` — tokens travel
  only in the header, never in a query parameter or URL.
- **Access token lifetime:** 60 minutes (configurable via
  `JWT_ACCESS_TOKEN_LIFETIME_MINUTES`).
- **Refresh token lifetime:** 1 day (configurable via
  `JWT_REFRESH_TOKEN_LIFETIME_DAYS`).
- **Signing key:** `JWT_SECRET_KEY` (falls back to Django's
  `SECRET_KEY` when unset). The C# telemetry service must use the same
  key to validate Django-issued tokens for SignalR subscriptions.
- **Login identifier:** email. The user model uses a UUID primary key;
  `username` is a legacy `AbstractUser` column derived from the email
  when the client does not send it, and is never used for login.

### POST /api/v1/auth/register

Creates a user and returns tokens. Password must be at least 8
characters and pass Django's password validators.

```bash
curl -X POST http://127.0.0.1:8000/api/v1/auth/register \
  -H 'Content-Type: application/json' \
  -d '{"name": "Ada Lovelace", "email": "ada@example.com", "password": "StrongPass123!"}'
```

Response — `201 Created`:

```json
{
  "user": {"id": "3fa85f64-5717-4562-b3fc-2c963f66afa6", "email": "ada@example.com", "name": "Ada Lovelace"},
  "access": "<jwt>",
  "refresh": "<jwt>"
}
```

### POST /api/v1/auth/login

```bash
curl -X POST http://127.0.0.1:8000/api/v1/auth/login \
  -H 'Content-Type: application/json' \
  -d '{"email": "ada@example.com", "password": "StrongPass123!"}'
```

Response — `200 OK`: same shape as register (`user`, `access`,
`refresh`). Wrong credentials return `401` with the error envelope
(see below), code `invalid_credentials`.

### POST /api/v1/auth/refresh

```bash
curl -X POST http://127.0.0.1:8000/api/v1/auth/refresh \
  -H 'Content-Type: application/json' \
  -d '{"refresh": "<refresh_token>"}'
```

Response — `200 OK`: `{"access": "<new_jwt>"}` (SimpleJWT's standard
refresh response). An invalid or expired refresh token returns `401`
through the standard error envelope.

## Error envelope

Every error response has exactly this shape
(`api-gateway/apps/common/exceptions.py`):

```json
{"error": {"code": "validation_error", "message": "Validation failed.", "details": {...}, "request_id": "…"}}
```

- `code` — a stable machine-readable string derived from the HTTP
  status: `400 → validation_error`, `401 → unauthenticated`,
  `403 → forbidden`, `404 → not_found`, `405 → method_not_allowed`,
  `409 → conflict`, `422 → unprocessable`, `429 → rate_limited`,
  anything else → `error`; unhandled exceptions → `internal_error`
  with status 500.
- `message` — human-readable summary. For validation errors this is the
  generic `"Validation failed."` and the field-level detail lives in
  `details`.
- `details` — field-level errors (for validation) or `{}`.
- `request_id` — a fresh UUID generated per error response. It is not a
  request-correlation ID carried through the system; it only identifies
  the error response itself.

### Examples

Validation error — `400`:

```json
{
  "error": {
    "code": "validation_error",
    "message": "Validation failed.",
    "details": {"parameters.samples": "samples must be an integer between 1 and 1000000000."},
    "request_id": "9b2f0e1a-…"
  }
}
```

Bad credentials — `401` (this one is built by the login view itself,
not the generic handler, but it uses the same envelope):

```json
{
  "error": {
    "code": "invalid_credentials",
    "message": "Email or password is incorrect.",
    "details": {},
    "request_id": "…"
  }
}
```

> Note: the generic handler maps a 401 to code `unauthenticated`, while
> the login view uses the more specific `invalid_credentials`. Both are
> 401s in the same envelope shape.

Unknown job — `404`:

```json
{
  "error": {
    "code": "not_found",
    "message": "Not found.",
    "details": {},
    "request_id": "…"
  }
}
```

**Ownership is enforced by returning 404, never 403.** Every job,
task, result, and event lookup is scoped to `owner=request.user`
(`get_object_or_404` on an owner-filtered queryset). Another user's job
is indistinguishable from a nonexistent one. A 403 is therefore never
the answer to a cross-user access attempt; the generic handler's
`forbidden` code exists for completeness but is not the ownership
mechanism.

Conflict — `409`: cancelling a job that is already in a terminal state
returns code `conflict` with message `Job is already COMPLETED.` (etc.).

## Pagination

Job listing uses DRF page-number pagination
(`apps/common/pagination.py`, configured in settings):

- Default `page_size`: **25**; `?page_size=` may raise it up to
  **100**.
- Response shape is DRF's standard page envelope:

```json
{"count": 42, "next": "http://127.0.0.1:8000/api/v1/jobs?page=2", "previous": null, "results": [ … ]}
```

Task and event sub-resources (`GET …/tasks`, `GET …/events`) return
plain JSON arrays, not paginated envelopes — they are returned directly
from the view, not through the paginator.

## Jobs

Job resource fields (`JobSerializer`): `id` (UUID), `name`,
`algorithm`, `parameters`, `execution`, `status`, `progress` (0–100
float), `created_at`, `started_at`, `completed_at`, `failure_reason`,
`revision`, `result` (UUID of the linked `JobResult`, or `null`),
`task_count`. All fields are read-only through the API; state changes
happen only via the endpoints below and via lifecycle events.

`status` is one of: `CREATED`, `QUEUED`, `SCHEDULING`, `RUNNING`,
`AGGREGATING`, `COMPLETED`, `FAILED`, `CANCELLING`, `CANCELLED`,
`TIMED_OUT`. Transitions are enforced by an explicit state machine
(`JOB_TRANSITIONS` in `apps/jobs/models.py`); illegal transitions raise
a validation error and are never applied.

### POST /api/v1/jobs — submit a job

```bash
curl -X POST http://127.0.0.1:8000/api/v1/jobs \
  -H "Authorization: Bearer $ACCESS" \
  -H 'Content-Type: application/json' \
  -d '{
    "name": "Monte Carlo Pi Estimation",
    "algorithm": "MONTE_CARLO_PI",
    "parameters": {"samples": 10000000, "seed": 42},
    "execution": {
      "mode": "DISTRIBUTED",
      "workers": 4,
      "threadsPerWorker": 2,
      "cpuRequestMillicores": 250,
      "cpuLimitMillicores": 1000,
      "memoryRequestMiB": 128,
      "memoryLimitMiB": 256,
      "maxRetries": 2,
      "timeoutSeconds": 300
    }
  }'
```

Response — `201 Created`: the job object, with `status: "QUEUED"` and
`task_count: 4`. Submission is synchronous through persistence: the job
row, its partitioned tasks, and the local `JOB_SUBMITTED` /
`JOB_QUEUED` event records are committed before the response is sent.
Publication of the `JOB_SUBMITTED` command to NATS happens via
`transaction.on_commit` immediately after the commit; if NATS is
unreachable the command is kept in the outbox and the 201 is still
returned — the job is never lost because publishing failed.

Validation failures return `400` with field errors in `details`
(see [Validation rules](#validation-rules)).

### GET /api/v1/jobs — list jobs

```bash
curl http://127.0.0.1:8000/api/v1/jobs \
  -H "Authorization: Bearer $ACCESS"
```

Returns the caller's own jobs only, newest first (`-created_at`),
paginated (25 per page). Query parameters:

| Parameter | Meaning |
| --- | --- |
| `?status=RUNNING` | Filter by exact status (upper-cased by the view). Any of the ten job states. |
| `?search=pi` | Case-insensitive substring match on the job name. |
| `?page=2` / `?page_size=50` | Pagination (max `page_size` 100). |

### GET /api/v1/jobs/{jobId} — job detail

```bash
curl http://127.0.0.1:8000/api/v1/jobs/<job-id> \
  -H "Authorization: Bearer $ACCESS"
```

`200 OK` with the job object. Unknown ID, or another user's job:
`404` with code `not_found`.

### POST /api/v1/jobs/{jobId}/cancel — cancel a job

```bash
curl -X POST http://127.0.0.1:8000/api/v1/jobs/<job-id>/cancel \
  -H "Authorization: Bearer $ACCESS"
```

Response — `200 OK`: the job object with `status: "CANCELLED"`.
Cancelling a job already in a terminal state returns `409`
(code `conflict`).

Behaviour to be aware of: the endpoint transitions the job
`→ CANCELLING → CANCELLED` and records `JOB_CANCELLED` locally in the
same request, and publishes `JOB_CANCEL_REQUESTED` to NATS so the
orchestrator deletes the corresponding Kubernetes Jobs by label. The
local record therefore shows `CANCELLED` immediately, before the
orchestrator has confirmed the worker Jobs are gone. If the
orchestrator later publishes its own `JOB_CANCELLED` lifecycle event,
the consumer applies it idempotently (a job already `CANCELLED` is a
terminal state; the duplicate transition is skipped and recorded).
Live cancellation of running worker Jobs is UNVERIFIED on a real
cluster — see `docs/architecture.md`.

### POST /api/v1/jobs/{jobId}/rerun — re-run a job

```bash
curl -X POST http://127.0.0.1:8000/api/v1/jobs/<job-id>/rerun \
  -H "Authorization: Bearer $ACCESS"
```

Response — `201 Created`: a **new** job object (new UUID) with the same
name, algorithm, parameters, and execution config as the source job,
freshly partitioned tasks, and a `JOB_SUBMITTED` local event carrying
`rerunOf: <source job id>`. The source job is untouched. Like `create`,
the `JOB_SUBMITTED` command is published via `transaction.on_commit`.

### GET /api/v1/jobs/{jobId}/tasks — list tasks

```bash
curl http://127.0.0.1:8000/api/v1/jobs/<job-id>/tasks \
  -H "Authorization: Bearer $ACCESS"
```

`200 OK`, plain JSON array (not paginated). Task fields: `id`,
`job`, `partition_index`, `samples`, `seed`, `status`, `attempt`,
`k8s_job_name`, `pod_name`, `started_at`, `completed_at`,
`error_message`. Task `status` is one of `PENDING`, `SUBMITTED`,
`RUNNING`, `SUCCEEDED`, `FAILED`, `RETRYING`, `CANCELLED`, governed by
its own explicit state machine (`TASK_TRANSITIONS`).

### GET /api/v1/jobs/{jobId}/events — list events

```bash
curl http://127.0.0.1:8000/api/v1/jobs/<job-id>/events \
  -H "Authorization: Bearer $ACCESS"
```

`200 OK`, plain JSON array (not paginated), ordered by
`created_at, sequence`. Event fields: `id`, `job`, `task` (nullable),
`event_id`, `event_type`, `sequence`, `source`, `payload`,
`created_at`. This is the authoritative local event log for the job,
including the locally recorded `JOB_SUBMITTED` / `JOB_QUEUED` events
that are never published to the NATS events stream.

### GET /api/v1/jobs/{jobId}/result — job result

```bash
curl http://127.0.0.1:8000/api/v1/jobs/<job-id>/result \
  -H "Authorization: Bearer $ACCESS"
```

`200 OK` once the job has completed:

```json
{
  "id": "…", "job": "…",
  "estimated_pi": 3.14159265, "absolute_error": 0.00000001,
  "total_samples": 10000000, "total_hits": 7853982,
  "workers": 4, "threads_per_worker": 2,
  "compute_duration_ms": 616, "end_to_end_duration_ms": 8420,
  "task_results": [
    {"taskId": "…", "partitionIndex": 0, "samples": 2500000, "hits": 1963495,
     "estimatedPi": 3.141592, "computeDurationMs": 152, "attempt": 1}
  ],
  "created_at": "2026-12-08T05:00:00Z"
}
```

Before completion (no result row exists) this returns `404`
(`not_found`) — the same code as an unknown or another user's job.
The result is stored idempotently (`get_or_create` on the job), so a
replayed `JOB_COMPLETED` event never creates a second result row.

### GET /api/v1/jobs/dashboard/stats — dashboard counters

```bash
curl http://127.0.0.1:8000/api/v1/jobs/dashboard/stats \
  -H "Authorization: Bearer $ACCESS"
```

`200 OK`:

```json
{"total_jobs": 12, "running_jobs": 1, "queued_jobs": 2, "completed_jobs": 7, "failed_jobs": 2}
```

Counts are scoped to the caller. `queued_jobs` covers `CREATED` /
`QUEUED` / `SCHEDULING`; `failed_jobs` covers `FAILED` / `TIMED_OUT`.

## Algorithms

### GET /api/v1/algorithms

```bash
curl http://127.0.0.1:8000/api/v1/algorithms \
  -H "Authorization: Bearer $ACCESS"
```

`200 OK`:

```json
{"algorithms": [
  {"id": "MONTE_CARLO_PI", "name": "Monte Carlo Pi Estimation",
   "description": "…", "available": true, "unavailable_reason": "",
   "required_parameters": ["samples", "seed"],
   "parameter_schema": {"samples": {"type": "integer", "minimum": 1, "maximum": 1000000000},
                        "seed": {"type": "integer", "minimum": 0}},
   "modes": ["SEQUENTIAL", "MULTITHREADED", "DISTRIBUTED"]},
  {"id": "MANDELBROT", "name": "Mandelbrot Fractal Rendering",
   "description": "…", "available": false,
   "unavailable_reason": "Mandelbrot ships after the Monte Carlo pipeline is stable.",
   "required_parameters": ["width", "height", "maxIterations"],
   "parameter_schema": {"width": {"type": "integer", "minimum": 16, "maximum": 4096},
                        "height": {"type": "integer", "minimum": 16, "maximum": 4096},
                        "maxIterations": {"type": "integer", "minimum": 1, "maximum": 10000}},
   "modes": ["MULTITHREADED", "DISTRIBUTED"]}
]}
```

## Health

### GET /health

```bash
curl http://127.0.0.1:8000/health
```

Unauthenticated. `200 OK` when both checks pass, `503` otherwise:

```json
{"status": "ok", "checks": {"database": "ok", "nats": "ok"}}
```

`status` is `"ok"` only when every check is `"ok"`; otherwise
`"degraded"`. The NATS check reports reachability of the JetStream
server, not the health of any consumer.

## Validation rules

All rules are enforced server-side in
`api-gateway/apps/jobs/validation.py` (`validate_job_payload`), with
limits from `JOB_LIMITS` in settings. The Rust orchestrator re-checks
the same limits before provisioning. The frontend also validates, but
frontend validation is never authoritative.

| Field | Rule |
| --- | --- |
| `name` | Required string, 1–128 characters (after trimming). |
| `algorithm` | Must be a known algorithm **and available**. |
| `parameters` | Required object. |
| `parameters.samples` | Integer (booleans rejected), **1 … 1,000,000,000** (`MAX_SAMPLES`). |
| `parameters.seed` | Integer (booleans rejected), **≥ 0**. Required for `MONTE_CARLO_PI`. |
| `execution` | Required object. |
| `execution.mode` | One of `SEQUENTIAL`, `MULTITHREADED`, `DISTRIBUTED`. |
| `execution.workers` | Integer, **1 … 16** (`MAX_WORKERS`). |
| `execution.threadsPerWorker` | Integer, **1 … 16** (`MAX_THREADS_PER_WORKER`). |
| `execution.cpuRequestMillicores` | Required integer, **10 … 8,000**. |
| `execution.cpuLimitMillicores` | Required integer, **10 … 16,000**; must be ≥ the request. |
| `execution.memoryRequestMiB` | Required integer, **10 … 8,192**. |
| `execution.memoryLimitMiB` | Required integer, **10 … 16,384**; must be ≥ the request. |
| `execution.maxRetries` | Required integer, **0 … 5** (`MAX_RETRIES`). |
| `execution.timeoutSeconds` | Required integer, **10 … 3,600** (`MAX_TIMEOUT_SECONDS`). |

Mode constraints (enforced in validation, not just documentation):

- `SEQUENTIAL` requires `workers = 1` **and** `threadsPerWorker = 1`.
- `MULTITHREADED` requires `workers = 1` (threads may be > 1).
- `DISTRIBUTED` has no such restriction; `workers` is the partition
  count, and Django creates one task per worker.

**Algorithm allowlist — read carefully.** The only executable
algorithm is `MONTE_CARLO_PI`. `MANDELBROT` appears in the shared
job-request schema's enum and in the registry, but the registry marks
it `available: false` with the reason above, so Django rejects a
`MANDELBROT` submission with a `400` (`"MANDELBROT is not available
yet: …"`). The Rust validator likewise rejects any algorithm other
than `MONTE_CARLO_PI`. Mandelbrot is therefore **not accepted and not
implemented** — no worker exists for it, and no code path claims
otherwise. (An earlier draft of this doc described it as "accepted but
rejected by workers"; that was wrong — the rejection happens at
submission, in Django.)

One known inconsistency: the shared schema
(`shared-contracts/jobs/job-request.schema.json`) lists the memory
minimum as 16, while the Django validator enforces 10. The Django
value (10) is what the API actually enforces; the schema should be
aligned to it.

### Full submission example (single-worker sequential)

```bash
curl -X POST http://127.0.0.1:8000/api/v1/jobs \
  -H "Authorization: Bearer $ACCESS" \
  -H 'Content-Type: application/json' \
  -d '{
    "name": "Pi sequential 10M",
    "algorithm": "MONTE_CARLO_PI",
    "parameters": {"samples": 10000000, "seed": 42},
    "execution": {
      "mode": "SEQUENTIAL", "workers": 1, "threadsPerWorker": 1,
      "cpuRequestMillicores": 250, "cpuLimitMillicores": 1000,
      "memoryRequestMiB": 64, "memoryLimitMiB": 256,
      "maxRetries": 2, "timeoutSeconds": 300
    }
  }'
```

## Telemetry API (C# service, port 5000)

The telemetry service exposes its own REST API, documented in full in
`docs/telemetry.md`. It is listed here because the frontend uses it
alongside Django's API. All per-job endpoints verify ownership against
Django first (caller's own JWT); unknown or other users' jobs answer
`404`, never `403`; if Django is unreachable the endpoint fails closed
with `503`.

| Endpoint | Description |
| --- | --- |
| `GET /health` | `{status, service, checks: {nats}, trackedJobs}`; `degraded` when the NATS consumer is down |
| `GET /api/v1/telemetry/jobs/{jobId}` | Full live projection (tasks, result, progress, failure reason) |
| `GET /api/v1/telemetry/jobs/{jobId}/timeline` | Up to 200 events, newest first |
| `GET /api/v1/telemetry/jobs/{jobId}/summary` | Compact progress/throughput summary |
| `GET /api/v1/telemetry/jobs/{jobId}/alerts` | Alerts for the job |
| `GET /api/v1/telemetry/alerts` | Alerts for the caller's own jobs (up to 100) |
| `GET /api/v1/telemetry/cluster` | Orchestrator health proxy: Kubernetes availability, NATS state, active/queued jobs |

## What is not in this API

- There is no endpoint to create, edit, or delete users beyond
  registration; no admin API is exposed to regular users (Django admin
  exists at `/admin/` for operators).
- There is no endpoint to submit arbitrary commands, executables,
  container images, or Kubernetes manifests. The only executable input
  is a named algorithm plus validated parameters.
- There is no endpoint that returns another user's data under any
  parameter. Ownership is enforced at the queryset level, not by a
  permission flag on the response.
- Benchmark runs (`benchmark_runs` table) have a serializer but no
  public endpoint in this milestone; the Benchmarks page shows measured
  numbers recorded in `docs/compute-engine.md`.
