# Database design — ComputeForge control plane

PostgreSQL 16 is the authoritative store for the Django control plane.
Only Django reads and writes these tables — the Rust orchestrator, the
C# telemetry service, and the C++ workers never touch the database.
Django owns all migrations (`api-gateway/apps/*/migrations/`).

Source of truth for this document: `api-gateway/apps/jobs/models.py`,
`api-gateway/apps/accounts/models.py`,
`api-gateway/apps/results/models.py`,
`api-gateway/apps/jobs/lifecycle.py`,
`api-gateway/apps/jobs/views.py`.

## Design principles

1. **Django is authoritative.** Jobs, tasks, attempts, events, results,
   the outbox, and the processed-event log all live here. If Django's
   rows and a telemetry projection disagree, Django wins.
2. **Ownership is a column, not a convention.** Every job carries an
   `owner` foreign key, and every query in the API filters on it. There
   is no code path that reads a job without scoping to its owner.
3. **State machines are enforced in code, not in the database.**
   `status` is a plain `CharField`; the legal transitions live in
   `JOB_TRANSITIONS` / `TASK_TRANSITIONS` in `models.py` and are
   enforced by `transition_to()`. The database does not (and cannot, in
   this schema) reject an illegal transition on its own — the
   application layer is the guard. A `CHECK` constraint on status
   values is a possible future hardening; it does not exist today.
4. **Flexible payloads are JSON, identities are typed.** Algorithm
   parameters, execution config, event payloads, and per-task results
   are `JSONField` (JSONB in PostgreSQL). IDs are UUIDs, money-like
   quantities (samples, hits) are `PositiveBigIntegerField`, and
   timestamps are timezone-aware datetimes.
5. **Idempotency is a table, not a hope.** `processed_events` and the
   `get_or_create` result write make replayed events harmless.

## Tables

### `users` — application users

Custom user model (`apps.accounts.models.User`, extends Django's
`AbstractUser`). Email is the login identifier (`USERNAME_FIELD =
"email"`); `id` is a UUID.

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4`, not editable |
| `email` | varchar, unique | Login identifier |
| `username` | varchar(150) | Legacy `AbstractUser` column. Derived from the email at registration when the client does not send it; never used for login. |
| `name` | varchar(128) | Display name, may be blank |
| `password` | varchar | Django password hash (PBKDF2 by default); never a plaintext password |
| `is_staff`, `is_active`, `is_superuser`, `last_login`, `date_joined`, `first_name`, `last_name` | — | Standard `AbstractUser` columns, managed by Django's auth system |

Standard Django auth support tables (`auth_group`,
`auth_user_groups`, `auth_user_user_permissions`, `django_migrations`,
etc.) exist as usual; they carry no ComputeForge business data.

### `jobs` — one row per submitted workload

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4` |
| `owner_id` | UUID (FK → `users.id`, `CASCADE`) | Job ownership. Deleting a user deletes their jobs. |
| `name` | varchar(128) | User-supplied job name |
| `algorithm` | varchar(32) | e.g. `MONTE_CARLO_PI` |
| `parameters` | JSONB | Algorithm parameters, e.g. `{"samples": 10000000, "seed": 42}` |
| `execution` | JSONB | Execution config: mode, workers, threadsPerWorker, CPU/memory request+limit, maxRetries, timeoutSeconds |
| `status` | varchar(16), default `CREATED` | One of the ten job states; see [State machines](#state-machines) |
| `progress` | float, default `0.0` | Overall progress on the 0–100 scale the frontend renders; updated from `TASK_PROGRESS` / `TASK_COMPLETED` events |
| `created_at` | timestamptz | `auto_now_add` |
| `started_at` | timestamptz, nullable | Set when `JOB_STARTED` is applied (first run only) |
| `completed_at` | timestamptz, nullable | Set on `COMPLETED`, `FAILED`, `CANCELLED`, `TIMED_OUT` |
| `failure_reason` | text, default `""` | Real failure cause, e.g. `kubernetes_unavailable: …` |
| `revision` | positive int, default `0` | Incremented on every `transition_to()` — an optimistic-concurrency counter in shape, though no API currently does compare-and-swap on it |
| `result_id` | UUID (FK → `job_results.id`, `SET_NULL`, nullable) | Link to the aggregated result, set once on completion |

Indexes: `(owner_id, created_at DESC)` — the job-list query;
`(status)` — dashboard counters and status filters. Default ordering:
`-created_at` (newest first).

`parameters` and `execution` are stored exactly as validated at
submission. They are the job's immutable configuration: nothing in the
codebase edits them after creation (a rerun creates a new job row
instead).

### `job_tasks` — one row per partition

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4` |
| `job_id` | UUID (FK → `jobs.id`, `CASCADE`) | Parent job |
| `partition_index` | positive int | 0-based; the partition's position in the exact split |
| `samples` | positive bigint | This partition's sample count; the partition sums equal the job total |
| `seed` | positive bigint | `base_seed + partition_index` — distinct random stream per partition |
| `status` | varchar(16), default `PENDING` | One of the seven task states |
| `attempt` | positive int, default `1` | Current attempt number, updated from `TASK_RETRYING` events |
| `k8s_job_name` | varchar(253), default `""` | e.g. `cf-9b2f0e1a-t0`, from `TASK_CREATED` / `TASK_STARTED` |
| `pod_name` | varchar(253), default `""` | Reserved for the pod name; populated by the orchestrator's monitoring path when known (no writer sets it in the code paths verified for this doc — see the gap note below) |
| `started_at` / `completed_at` | timestamptz, nullable | Stamped on `TASK_STARTED` / `TASK_COMPLETED` / `TASK_FAILED` |
| `error_message` | text, default `""` | Failure reason from `TASK_FAILED` |

Constraints and indexes: `UNIQUE (job_id, partition_index)` — a job
cannot have two tasks for the same partition, which is what makes the
logical task identity stable across retries. Index `(job_id, status)`.
Default ordering: `partition_index`.

### `job_attempts` — per-attempt execution records

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4` |
| `task_id` | UUID (FK → `job_tasks.id`, `CASCADE`) | Parent task |
| `attempt_number` | positive int | Attempt within the task |
| `started_at` | timestamptz | `auto_now_add` |
| `ended_at` | timestamptz, nullable | |
| `exit_code` | int, nullable | Worker/pod exit code when known |
| `message` | text, default `""` | Attempt outcome detail |

`UNIQUE (task_id, attempt_number)`. Default ordering:
`attempt_number`.

> Gap note: `JobAttempt` rows are defined in the model but no writer
> in the verified code paths creates them — the orchestrator reports
> attempts through events (`attempt` on the envelope,
> `TASK_RETRYING` payloads), and Django tracks the current attempt on
> `job_tasks.attempt`. Treat `job_attempts` as a defined-but-unpopulated
> table until a writer lands; do not assume attempt history is
> queryable from it today.

### `job_results` — aggregated result, one per completed job

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4` |
| `job_id` | UUID (FK → `jobs.id`, `CASCADE`) | `OneToOneField` — at most one result per job; `related_name="result_record"` |
| `estimated_pi` | float | `4 × total_hits / total_samples`, computed once by the orchestrator |
| `absolute_error` | float | `|estimated_pi − π|` against the reference π |
| `total_samples` | positive bigint | Must equal the job's requested total |
| `total_hits` | positive bigint | Sum of accepted per-task hits |
| `workers` | positive int | Partition count |
| `threads_per_worker` | positive int | |
| `compute_duration_ms` | positive int | Sum of accepted tasks' compute times |
| `end_to_end_duration_ms` | positive int | Wall-clock job duration measured by the orchestrator |
| `task_results` | JSONB (list) | Per-task contributions: `taskId`, `partitionIndex`, `samples`, `hits`, `estimatedPi`, `computeDurationMs`, `attempt` |
| `created_at` | timestamptz | `auto_now_add` |

**Idempotent storage — first valid result wins.** The Django consumer
stores the result with `JobResult.objects.get_or_create(job=job,
defaults={…})` inside `_apply_completion`. A replayed `JOB_COMPLETED`
event finds the existing row and creates nothing. The orchestrator
side of the same guarantee is the aggregator: the first valid RESULT
per logical task is accepted and later duplicates are ignored and
counted, and aggregation refuses to run unless every required task has
an accepted result and the summed samples equal the requested total.
Together these mean a retried attempt can never contribute a second
set of samples to the final numbers.

### `job_events` — authoritative local event log

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4` |
| `job_id` | UUID (FK → `jobs.id`, `CASCADE`) | Parent job |
| `task_id` | UUID (FK → `job_tasks.id`, `SET_NULL`, nullable) | Task the event concerns, if any |
| `event_id` | UUID, unique | The event envelope's `eventId`; the dedup key |
| `event_type` | varchar(32) | e.g. `JOB_SCHEDULING`, `TASK_PROGRESS` |
| `sequence` | positive int, default `0` | Per-job sequence from the event, or the next local sequence when absent |
| `source` | varchar(32), default `"django"` | `django` / `orchestrator` / `worker` / `telemetry` / `frontend` |
| `payload` | JSONB | Event payload as published |
| `created_at` | timestamptz | `auto_now_add` (arrival time at Django, not the event's own timestamp) |

Indexes: `(job_id, created_at)`, `(event_id)`. Default ordering:
`created_at, sequence`. This table holds both the locally recorded
events (`JOB_SUBMITTED`, `JOB_QUEUED`, recorded at submission time and
never published to NATS) and the orchestrator events applied by the
consumer. It is the job's audit trail and the telemetry service's seed
source.

### `processed_events` — dedup log

| Column | Type | Notes |
| --- | --- | --- |
| `event_id` | UUID (PK) | The event envelope's `eventId` |
| `job_id` | UUID (FK → `jobs.id`, `CASCADE`, nullable) | Job the event belonged to; `NULL` for unknown-job events |
| `processed_at` | timestamptz | `auto_now_add` |

One row per applied-or-skipped event. `apply_event` checks this table
first: a replay returns `"duplicate"` without touching the job. An
event for an unknown job is recorded here too (with `job_id = NULL`)
and skipped — that skip is permanent (see the caveat in
[Known limitations](#known-limitations)). There is no expiry or
compaction of this table in the current code; it grows by one row per
event, which is the intended trade-off for exact dedup.

### `outbox_events` — durable unpublished publications

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4` |
| `subject` | varchar(128) | NATS subject, e.g. `computeforge.commands.jobs.submit` |
| `payload` | JSONB | The full event envelope |
| `status` | varchar(16) | `PENDING` / `SENT` / `FAILED` |
| `attempts` | positive int, default `0` | Publish attempts |
| `last_error` | text, default `""` | Last publish failure, for diagnosis |
| `created_at` / `updated_at` | timestamptz | `auto_now_add` / `auto_now` |

Index: `(status, created_at)` — the retry query. The `retry_outbox`
management command replays `PENDING` rows in creation order and marks
a row `SENT` only after JetStream acknowledges the publish. Outbox
rows are written only on publish failure; the happy path publishes
directly and writes no outbox row.

### `benchmark_runs` — measured execution comparisons

| Column | Type | Notes |
| --- | --- | --- |
| `id` | UUID (PK) | `default=uuid4` |
| `job_id` | UUID (FK → `jobs.id`, `CASCADE`) | The measured job |
| `strategy` | varchar(32) | e.g. `SEQUENTIAL`, `MULTITHREADED`, `DISTRIBUTED` |
| `workers` / `threads_per_worker` | positive int | Configuration under test |
| `total_samples` | positive bigint | |
| `compute_duration_ms` / `end_to_end_duration_ms` | positive int | Measured durations |
| `throughput_samples_per_sec` | float | |
| `failure_count` | positive int, default `0` | |
| `created_at` | timestamptz | `auto_now_add` |

Default ordering: `-created_at`. Like `job_attempts`, this table is
defined with a serializer but has **no public API endpoint and no
verified writer in the current code** — benchmark numbers for this
milestone live in `docs/compute-engine.md` and the
`benchmarks/monte-carlo-local-results.ndjson` records, not in this
table. Do not assume it is populated.

### Tables the spec mentions but this schema does not have

The spec's database section lists `job_events`, `processed_events`,
`outbox_events`, and `benchmark_runs` (all present above) plus optional
`alerts`, `resource_snapshots`, and `workload_templates`. The optional
three are **not implemented**: alerts are a telemetry-side derivation
and are logged, not persisted, by Django's consumer. There is also no
separate `job_results` history table beyond the one-to-one result row.

## State machines

Enforced in `apps/jobs/models.py` by `transition_to()`; illegal
transitions raise `ValidationError` and change nothing. The consumer
treats such a rejection as "skipped" (recorded as processed, never
applied), so stale events can never overwrite a terminal state.

Job transitions (`JOB_TRANSITIONS`):

| From | To |
| --- | --- |
| `CREATED` | `QUEUED`, `FAILED`, `CANCELLED` |
| `QUEUED` | `SCHEDULING`, `CANCELLING`, `FAILED` |
| `SCHEDULING` | `RUNNING`, `CANCELLING`, `FAILED`, `TIMED_OUT` |
| `RUNNING` | `AGGREGATING`, `CANCELLING`, `FAILED`, `TIMED_OUT` |
| `AGGREGATING` | `COMPLETED`, `FAILED`, `CANCELLING` |
| `CANCELLING` | `CANCELLED`, `FAILED` |
| `COMPLETED`, `FAILED`, `CANCELLED`, `TIMED_OUT` | — terminal |

Task transitions (`TASK_TRANSITIONS`):

| From | To |
| --- | --- |
| `PENDING` | `SUBMITTED`, `CANCELLED` |
| `SUBMITTED` | `RUNNING`, `FAILED`, `CANCELLED` |
| `RUNNING` | `SUCCEEDED`, `FAILED`, `RETRYING`, `CANCELLED` |
| `RETRYING` | `SUBMITTED`, `FAILED`, `CANCELLED` |
| `SUCCEEDED`, `FAILED`, `CANCELLED` | — terminal |

`revision` on `jobs` increments on every job transition. It is a
monotonic counter that lets a reader detect that a row changed; it is
not currently used for optimistic locking anywhere.

## Outbox pattern and the pre-commit publish race

Job submission follows this order, and the order matters:

1. `BEGIN` transaction.
2. Create the `jobs` row, its `job_tasks` rows (exact partition),
   and the local `JOB_SUBMITTED` / `JOB_QUEUED` event rows.
3. Transition `CREATED → QUEUED`.
4. `COMMIT`.
5. **Only then**, via `transaction.on_commit`, publish `JOB_SUBMITTED`
   to `computeforge.commands.jobs.submit`. If the publish raises, write
   an `outbox_events` row (`PENDING`) instead; the `retry_outbox`
   command replays it later.

The `rerun` endpoint follows the same ordering for the new job.

**The bug this ordering fixes (found live, real, data-losing).**
Django originally published `JOB_SUBMITTED` *inside* the transaction,
before the job row committed. The orchestrator could consume the
command and emit lifecycle events within milliseconds — before the
consumer could see the row. The consumer then permanently skipped
those events as "unknown job" (recording them in `processed_events`),
and the job stalled in `QUEUED` forever. This was observed live: two
consecutive jobs had their first events skipped, with the event's
`created_at` 23–71 ms before the consumer's lookup while the
transaction was still open. The fix was publishing via
`transaction.on_commit` in `create()` and `rerun()`, and it is pinned
by a regression test proving the publish does not happen inside the
transaction. The one stuck job was repaired to `FAILED` with its real
reason.

Two consequences worth remembering:

- The outbox is a **fallback for publish failure**, not the normal
  path. The normal path publishes directly after commit. A row appears
  in `outbox_events` only when NATS was unreachable at publish time.
- The consumer's unknown-job skip is **permanent**. Because publishing
  now happens only after commit, an unknown-job event should not occur
  in normal operation — but if a future producer ever published early
  again, those events would be silently lost instead of failing loudly.
  That is a known limitation, not a schema flaw.

## ProcessedEvent dedup

`apply_event` (the consumer's entry point) applies each event at most
once:

1. Parse and validate `eventId` / `jobId` (must be UUIDs) and
   `eventType`; reject a non-object payload.
2. If `eventId` is already in `processed_events`, return `"duplicate"`.
3. If the job does not exist, record the `eventId` (with `job_id =
   NULL`) and return `"skipped: unknown job"`.
4. If the type is one Django already records locally
   (`JOB_SUBMITTED`, `JOB_QUEUED`, `JOB_CANCEL_REQUESTED`), record it
   and return `"skipped: already recorded by the API"`.
5. Otherwise, in a transaction: apply the state transition and
   `get_or_create` the `job_events` row. A `ValidationError` (illegal
   transition, unknown task reference, unknown event type) is caught
   outside the transaction, the `eventId` is recorded as processed,
   and the outcome is `"skipped: <reason>"`.
6. On success, record the `eventId` and return `"applied"`.

The consumer acks the NATS message only after step 5 or 6 completes
(or after recording a skip). Unexpected errors (database failure,
malformed envelope) are not acked, so JetStream redelivers.

## Ownership

- `jobs.owner_id` is the single ownership link. Tasks, attempts,
  events, and results are owned transitively through their job.
- Every API lookup filters `owner=request.user` before fetching the
  object (`get_object_or_404(Job, id=…, owner=request.user)`), so a
  cross-user access returns 404, never 403. The `IsOwner` permission
  class exists as a second line of defence for object access.
- The telemetry service enforces the same rule from its side: it
  verifies ownership against Django before serving a job's telemetry
  or allowing a SignalR subscription, and answers 404 for unknown or
  other users' jobs.
- There is no row-level security in PostgreSQL itself; ownership is an
  application-layer guarantee. Any future direct database access must
  respect it.

## Migrations

- Django owns all migrations; no other service may alter the schema.
- The `jobs` app's migrations create `jobs`, `job_tasks`,
  `job_attempts`, `job_events`, `processed_events`, and
  `outbox_events`; the `results` app creates `job_results` and
  `benchmark_runs`; the `accounts` app creates `users`.
- Migration order matters at deploy time: the Django Deployment runs
  migrations from an init container before gunicorn starts, so the
  schema exists before the API serves traffic.

## Environment caveat — VM restart data loss (not a schema flaw)

On 2026-12-08 ~05:40 EST the VM restarted and the PostgreSQL cluster
data — stored under `/var`, which is ephemeral in this environment —
was gone. The database was recreated from scratch (role + database +
migrations + test users). NATS JetStream data under `~/nats-data`
survived, and all repo code was unaffected. This is an environment
fact about where the local Postgres data directory lives in this VM,
not a defect in the schema, the migrations, or the outbox/dedup
design. In the Kubernetes deployment, PostgreSQL runs as a StatefulSet
with a PersistentVolumeClaim, which is the durable arrangement; the
local nohup-process Postgres in this VM has no such protection.
Services run as nohup processes here and do not survive a restart
either.
