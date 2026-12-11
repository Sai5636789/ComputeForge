# Event contracts — NATS JetStream

ComputeForge's services communicate through NATS JetStream. Django
publishes commands; the Rust orchestrator consumes commands and publishes
lifecycle events; Django and the C# telemetry service consume those
events independently. The C++ worker never touches NATS — it prints
newline-delimited JSON to stdout, and the orchestrator translates that
into events.

Canonical schemas live in `shared-contracts/`:

- `shared-contracts/events/lifecycle-event.schema.json` — the event
  envelope (all event types).
- `shared-contracts/jobs/job-request.schema.json` — the `JOB_SUBMITTED`
  command payload.
- `shared-contracts/results/task-result.schema.json` — the worker RESULT
  record the orchestrator validates before aggregating.

Every service validates at its boundary: Django validates events against
the lifecycle schema when building them (`apps/events/nats_client.py`,
`build_event`); the orchestrator deserializes commands and worker log
lines into typed serde structs (`orchestrator/src/contracts.rs`); the
telemetry service validates `schemaVersion`, known `eventType`, UUID
`jobId`/`eventId`, and known `source` before applying anything.

## Streams

| Stream | Subjects | Purpose |
| --- | --- | --- |
| `COMPUTE_JOBS` | `computeforge.commands.jobs.submit`, `computeforge.commands.jobs.cancel` | Durable job commands from Django to the orchestrator |
| `COMPUTE_EVENTS` | `computeforge.events.jobs.lifecycle`, `computeforge.events.tasks.lifecycle`, `computeforge.events.tasks.progress`, `computeforge.events.alerts` | Normalized lifecycle / progress / alert events from the orchestrator to Django and telemetry |

Stream names are configurable via `NATS_STREAM_JOBS` /
`NATS_STREAM_EVENTS` (Django settings) and the orchestrator config, but
the defaults above are what every deployment in this repo uses. Django's
publisher creates a stream on first use if it does not exist
(`_ensure_streams` in `nats_client.py`); no retention policy beyond
JetStream's defaults is configured in code — retention tuning is
UNVERIFIED and not documented as set anywhere.

## Event envelope

Every message on every subject is one JSON object with this envelope
(`schemaVersion` is always `1`):

```json
{
  "schemaVersion": 1,
  "eventId": "3fa85f64-5717-4562-b3fc-2c963f66afa6",
  "eventType": "TASK_PROGRESS",
  "jobId": "9b2f0e1a-0000-4000-8000-000000000000",
  "taskId": "11111111-1111-4111-8111-111111111111",
  "attempt": 1,
  "sequence": 15,
  "timestamp": "2026-12-08T05:00:00.123456Z",
  "source": "orchestrator",
  "payload": { "completedSamples": 500000, "totalSamples": 2500000, "overallTotalSamples": 10000000, "overallProgress": 20.0 }
}
```

| Field | Type | Required | Notes |
| --- | --- | --- | --- |
| `schemaVersion` | integer | yes | Always `1` (`const` in the schema). |
| `eventId` | UUID string | yes | **The dedup key.** New UUID per event; see [Deduplication](#deduplication). |
| `eventType` | string (enum) | yes | One of the 17 types in the schema (listed under each subject below). |
| `jobId` | UUID string | yes | The Django job UUID. |
| `taskId` | UUID string | no | Present on task-scoped events; absent on job-scoped events. |
| `attempt` | integer ≥ 1 | no | The task attempt the event belongs to. |
| `sequence` | integer ≥ 0 | no | Per-job monotonic counter maintained by the **orchestrator only** (`EventPublisher::next_sequence`). It restarts at 0 if the orchestrator restarts — it is not a global ordering key and must not be treated as one across restarts. Django stores the sequence as given and orders its local event log by arrival (`created_at, sequence`). |
| `timestamp` | ISO-8601 UTC | yes | Producer's wall-clock time at publish. |
| `source` | string (enum) | yes | One of `django`, `orchestrator`, `worker`, `telemetry`, `frontend`. |
| `payload` | object | — | Not listed in the schema's `required` array, but every event the code produces carries one (possibly `{}`). Django's consumer rejects a non-object payload. |

## Subjects

### `computeforge.commands.jobs.submit` — stream `COMPUTE_JOBS`

| | |
| --- | --- |
| **Publisher** | Django API (`POST /api/v1/jobs`, `POST …/rerun`), via `transaction.on_commit` — published only after the job row commits. On publish failure the event is written to the outbox instead. |
| **Subscribers** | Rust orchestrator, durable pull consumer `orchestrator-commands-submit` (deliver policy NEW, explicit ack, ack_wait 60 s, max_deliver 5). |
| **Event type** | `JOB_SUBMITTED` (envelope `source: "django"`, no `taskId`). |
| **Payload** | The validated job request, exactly as Django persisted it: |

```json
{
  "name": "Monte Carlo Pi Estimation",
  "algorithm": "MONTE_CARLO_PI",
  "parameters": {"samples": 10000000, "seed": 42},
  "execution": {
    "mode": "DISTRIBUTED", "workers": 4, "threadsPerWorker": 2,
    "cpuRequestMillicores": 250, "cpuLimitMillicores": 1000,
    "memoryRequestMiB": 128, "memoryLimitMiB": 256,
    "maxRetries": 2, "timeoutSeconds": 300
  },
  "tasks": [
    {"taskId": "…", "partitionIndex": 0, "samples": 2500000, "seed": 42},
    {"taskId": "…", "partitionIndex": 1, "samples": 2500000, "seed": 43},
    {"taskId": "…", "partitionIndex": 2, "samples": 2500000, "seed": 44},
    {"taskId": "…", "partitionIndex": 3, "samples": 2500000, "seed": 45}
  ]
}
```

The orchestrator validates this request against the shared contract and
**cross-checks Django's `tasks` list against its own partitioning rule**
(exact split, remainder to earliest partitions, seeds `base + index`).
A mismatch is a validation failure, not a silent correction.

### `computeforge.commands.jobs.cancel` — stream `COMPUTE_JOBS`

| | |
| --- | --- |
| **Publisher** | Django API (`POST /api/v1/jobs/{jobId}/cancel`), published immediately (not via `on_commit` — see note below). |
| **Subscribers** | Rust orchestrator, durable pull consumer `orchestrator-commands-cancel` (same ack/deliver settings as the submit consumer). |
| **Event type** | `JOB_CANCEL_REQUESTED` (envelope `source: "django"`, no `taskId`). |
| **Payload** | `{"reason": "user requested"}` |

Note: unlike submission, the cancel publish is **not** deferred with
`transaction.on_commit` in the current code — the cancel endpoint
transitions the job to `CANCELLED` locally in the same request and
publishes the command directly via `publish_or_outbox`. If that publish
fails, the command is written to the outbox for retry, so the request
is still not lost.

### `computeforge.events.jobs.lifecycle` — stream `COMPUTE_EVENTS`

| | |
| --- | --- |
| **Publisher** | Rust orchestrator (`EventPublisher`, `source: "orchestrator"`). |
| **Subscribers** | Django lifecycle consumer (`django-lifecycle`); C# telemetry consumer (`telemetry-events`). Both are durable, independent consumers — each receives every event. |
| **Event types** | `JOB_SCHEDULING`, `JOB_STARTED`, `JOB_AGGREGATING`, `JOB_COMPLETED`, `JOB_FAILED`, `JOB_CANCELLED`, `JOB_TIMED_OUT`. (`JOB_SUBMITTED`, `JOB_QUEUED`, and `JOB_CANCEL_REQUESTED` are **never** published on this subject — Django records them locally only. The Django consumer treats them as "already recorded by the API" if they are ever replayed.) |

Payloads (all job-scoped: no `taskId`):

| Event type | Payload | Meaning |
| --- | --- | --- |
| `JOB_SCHEDULING` | `{}` | Orchestrator accepted the job and is creating worker Jobs. |
| `JOB_STARTED` | `{}` | First worker Job observed running. |
| `JOB_AGGREGATING` | `{}` | All tasks accepted; aggregation is running. |
| `JOB_COMPLETED` | See below | Aggregated result. |
| `JOB_FAILED` | `{"reason": "<string>"}` | Terminal failure; `reason` is the real cause, e.g. `kubernetes_unavailable: no kubernetes configuration: …` or `aggregation failed: …`. |
| `JOB_CANCELLED` | `{"reason": "cancel requested"}` | Worker Jobs deleted (or deletion attempted) after a cancel command. |
| `JOB_TIMED_OUT` | `{"reason": "a task exceeded its execution deadline"}` | A task hit `activeDeadlineSeconds`. |

`JOB_COMPLETED` payload — the aggregated result (field names are
camelCase, matching `JobResult` storage in Django):

```json
{
  "estimatedPi": 3.14159265, "absoluteError": 0.00000001,
  "totalSamples": 10000000, "totalHits": 7853982,
  "workers": 4, "threadsPerWorker": 2,
  "computeDurationMs": 616, "endToEndDurationMs": 8420,
  "failureCount": 0, "retryCount": 0,
  "taskResults": [
    {"taskId": "…", "partitionIndex": 0, "samples": 2500000, "hits": 1963495,
     "estimatedPi": 3.141592, "computeDurationMs": 152, "attempt": 1}
  ]
}
```

`computeDurationMs` is the sum of the accepted tasks' compute times
(or the orchestrator's aggregation of them — see
`orchestrator/src/aggregation.rs`); `endToEndDurationMs` is the
wall-clock time from the orchestrator starting the job to aggregation
completing. Django stores this payload idempotently via
`JobResult.objects.get_or_create(job=job, …)`.

### `computeforge.events.tasks.lifecycle` — stream `COMPUTE_EVENTS`

| | |
| --- | --- |
| **Publisher** | Rust orchestrator (`source: "orchestrator"`). |
| **Subscribers** | Django lifecycle consumer; C# telemetry consumer. |
| **Event types** | `TASK_CREATED`, `TASK_STARTED`, `TASK_COMPLETED`, `TASK_FAILED`, `TASK_RETRYING`. |

All are task-scoped (`taskId` present, `attempt` present). Payloads:

| Event type | Payload |
| --- | --- |
| `TASK_CREATED` | `{"partitionIndex": 0, "samples": 2500000, "seed": 42, "k8sJobName": "cf-9b2f0e1a-t0"}` |
| `TASK_STARTED` | `{"k8sJobName": "cf-9b2f0e1a-t0"}` |
| `TASK_COMPLETED` | `{"samples": 2500000, "hits": 1963495, "estimatedPi": 3.141592, "computeDurationMs": 152}` |
| `TASK_FAILED` | `{"reason": "<string>"}` — pod/container failure reason, or `malformed or missing result: …`. |
| `TASK_RETRYING` | `{"reason": "pod failed, Kubernetes retrying", "attempt": 2}` |

Django's handling: `TASK_CREATED` moves the task `PENDING → SUBMITTED`
and stores `k8sJobName`; `TASK_STARTED` moves it to `RUNNING` and
stamps `started_at`; `TASK_COMPLETED` moves it to `SUCCEEDED`, stamps
`completed_at`, and applies overall progress; `TASK_FAILED` moves it to
`FAILED` and stores the reason in `error_message`; `TASK_RETRYING`
moves it to `RETRYING` and updates `attempt`.

### `computeforge.events.tasks.progress` — stream `COMPUTE_EVENTS`

| | |
| --- | --- |
| **Publisher** | Rust orchestrator, forwarding parsed C++ worker PROGRESS lines. |
| **Subscribers** | Django lifecycle consumer; C# telemetry consumer. |
| **Event type** | `TASK_PROGRESS` (task-scoped, `attempt` present). |
| **Payload** | |

```json
{
  "completedSamples": 500000,
  "totalSamples": 2500000,
  "overallTotalSamples": 10000000,
  "overallProgress": 20.0
}
```

- `completedSamples` / `totalSamples` are this task's counts, from the
  worker's PROGRESS line.
- `overallTotalSamples` is the job's total requested samples (from the
  original request), so consumers can compute progress even before all
  tasks exist.
- `overallProgress` is 0–100, computed by the orchestrator as
  (sum of completed samples across tasks) / (job total) × 100.
- The orchestrator forwards progress under a watermark: a stale
  completion count never moves progress backwards. The telemetry
  service applies the same watermark on its side.
- Django stores `overallProgress` on `Job.progress` (0–100 scale, as
  the frontend renders). `TASK_PROGRESS` does not change any task
  state.

Progress volume is bounded at the source: the worker emits at most one
PROGRESS line per 5% of its work plus the final 100% line.

### `computeforge.events.alerts` — stream `COMPUTE_EVENTS`

| | |
| --- | --- |
| **Publisher** | Rust orchestrator. |
| **Subscribers** | C# telemetry consumer (alerts are surfaced live and via the telemetry REST API). Django's consumer logs `ALERT_CREATED` and does **not** persist it — there is no alerts table. |
| **Event type** | `ALERT_CREATED` (task-scoped when it concerns a task). |
| **Payload** | `{"severity": "error", "message": "task 2 failed: <reason>"}` |

The telemetry service also generates its own alerts from lifecycle
events (job/task failure, timeout, retry exhaustion, prolonged pending,
missing result, worker termination) — those are a telemetry-side
derivation, not messages on this subject. See `docs/telemetry.md`.

## Deduplication

- **Event IDs are UUIDs and are the dedup key everywhere.**
  `eventId` is generated once per event (`uuid4` in Django,
  `Uuid::new_v4()` in Rust).
- **JetStream-level:** the orchestrator publishes with the header
  `Nats-Msg-Id: <eventId>`, so JetStream deduplicates accidental
  re-publishes of the same event.
- **Django:** `apply_event` records every `eventId` in
  `ProcessedEvent` before applying it. A replay returns `"duplicate"`
  and is acked without re-applying. Illegal or stale events are
  recorded as processed and skipped — they never overwrite a terminal
  state and never block the consumer.
- **Orchestrator:** an in-memory registry of consumed `jobId`s ignores
  re-delivered `JOB_SUBMITTED` commands within one process run; Job
  creation is idempotent by deterministic name
  (`cf-<uuid8>-t<partition>`), so a re-delivery can never create a
  second logical workload. Note the registry is in-memory: it does not
  survive an orchestrator restart (reconciliation from cluster Jobs
  covers admitted jobs instead).
- **Telemetry:** the store keeps a bounded set of seen event IDs
  (20,000). Duplicates are ignored; terminal states are never
  overwritten by stale events.

## Ack rules

| Consumer | Ack policy |
| --- | --- |
| Orchestrator command consumers | Ack **only after durable acceptance** — worker Jobs created, or the job failed with a recorded reason. A validation failure is acked after publishing `JOB_FAILED` (it is a terminal outcome, not a retryable error). |
| Django lifecycle consumer (`django-lifecycle`) | Ack only after the event is applied **or** recorded as processed (`duplicate` / `skipped`). Unexpected errors (database failure, malformed envelope) are **not** acked, so JetStream redelivers. Unparseable messages are acked and logged (poison messages never block the stream). |
| Telemetry consumer (`telemetry-events`) | Ack after successful processing; invalid events are logged and acked (poison messages never block the stream); a handler failure leaves the message unacknowledged for bounded redelivery. |

## Delivery guarantees

- **At-least-once, everywhere.** JetStream durable consumers with
  explicit acks, `max_deliver: 5`, and ack timeouts (60 s orchestrator,
  30 s telemetry; Django's consumer uses the nats-py default ack wait
  — no explicit `ack_wait` is set in `consume_events.py`) mean a
  message can be delivered more than once. **Duplicates are possible
  and are handled** by the dedup mechanisms above. The system never
  claims exactly-once delivery or exactly-once execution.
- **Ordering is not guaranteed across subjects or consumers.** Events
  for one job can arrive out of order (notably after a redelivery).
  Consumers therefore enforce legal state transitions and refuse to
  overwrite terminal states, rather than assuming arrival order. The
  orchestrator's per-job `sequence` is monotonic within one process
  run only; it restarts at 0 after a restart and is not a reliable
  global order.
- **Deliver policy is NEW for all three consumers.** Each durable
  consumer only receives messages published after it first starts.
  Events published before a consumer's first creation are not replayed
  to it. The telemetry service compensates with its Django seed; the
  Django consumer relies on Django publishing only after commit.
- **Bounded redelivery:** `max_deliver: 5` on the orchestrator and
  telemetry consumers. After that JetStream stops redelivering (the
  Django consumer's docstring notes the stream's default dead-letter
  behaviour applies). No redelivery policy beyond this is configured
  in code.

## Job lifecycle states

Authoritative job states (`JOB_STATUSES` in Django; mirrored in the
orchestrator and telemetry):

```text
CREATED → QUEUED → SCHEDULING → RUNNING → AGGREGATING → COMPLETED
                                  │           │
                                  ├─→ FAILED (from QUEUED, SCHEDULING, RUNNING, AGGREGATING)
                                  ├─→ TIMED_OUT (from SCHEDULING, RUNNING)
                                  └─→ CANCELLING → CANCELLED (from QUEUED, SCHEDULING, RUNNING, AGGREGATING)
```

Full legal transition table (`JOB_TRANSITIONS`, Django is the authority):

| From | To |
| --- | --- |
| `CREATED` | `QUEUED`, `FAILED`, `CANCELLED` |
| `QUEUED` | `SCHEDULING`, `CANCELLING`, `FAILED` |
| `SCHEDULING` | `RUNNING`, `CANCELLING`, `FAILED`, `TIMED_OUT` |
| `RUNNING` | `AGGREGATING`, `CANCELLING`, `FAILED`, `TIMED_OUT` |
| `AGGREGATING` | `COMPLETED`, `FAILED`, `CANCELLING` |
| `CANCELLING` | `CANCELLED`, `FAILED` |
| `COMPLETED`, `FAILED`, `CANCELLED`, `TIMED_OUT` | — (terminal; no outgoing transitions) |

Notes:

- `JOB_CANCELLED` is routed through `CANCELLING` in the Django
  consumer: `RUNNING → CANCELLED` is not a legal transition, so the
  handler transitions to `CANCELLING` first (when the job is in
  `QUEUED`, `SCHEDULING`, `RUNNING`, or `AGGREGATING`) and then to
  `CANCELLED`, cancelling all open tasks.
- If aggregation already started, completion wins over cancellation in
  the orchestrator.
- The cancel API endpoint transitions the job to `CANCELLED` locally
  in the same request (see `docs/api-design.md`); the orchestrator's
  `JOB_CANCELLED` event for the same job is then idempotent.

## Task lifecycle states

```text
PENDING → SUBMITTED → RUNNING → SUCCEEDED
                        │  └─→ RETRYING → SUBMITTED …
                        ├─→ FAILED
                        └─→ CANCELLED (from PENDING, SUBMITTED, RUNNING, RETRYING)
```

Full legal transition table (`TASK_TRANSITIONS`):

| From | To |
| --- | --- |
| `PENDING` | `SUBMITTED`, `CANCELLED` |
| `SUBMITTED` | `RUNNING`, `FAILED`, `CANCELLED` |
| `RUNNING` | `SUCCEEDED`, `FAILED`, `RETRYING`, `CANCELLED` |
| `RETRYING` | `SUBMITTED`, `FAILED`, `CANCELLED` |
| `SUCCEEDED`, `FAILED`, `CANCELLED` | — (terminal) |

Task identity is the logical task (`taskId` UUID), not the attempt:
retries of the same task share one `taskId`, and the first valid RESULT
for a task wins in aggregation — a retried attempt can never contribute
a second set of samples.

## Partitioning rule

Samples are split exactly, with no loss and no duplication. Both Django
(`apps/jobs/partitioning.py`) and Rust
(`orchestrator/src/partitioning.rs`) implement the identical rule, and
the orchestrator cross-checks Django's task list against it:

- `base = total_samples // workers`, `remainder = total_samples % workers`.
- Partition `i` gets `base + 1` samples if `i < remainder`, else `base`.
- Example from the spec: 10,000,003 samples / 4 workers →
  2,500,001, 2,500,001, 2,500,001, 2,500,000.
- Per-partition seed: `seed = base_seed + partition_index`. Distinct
  seeds give distinct random streams, so workers never reuse the same
  points. (Inside one worker, threads use `seed + golden_ratio × (i+1)`
  for thread `i` — see `docs/compute-engine.md`.)
- SEQUENTIAL and MULTITHREADED modes always produce exactly one
  partition (`workers` is forced to 1 by validation).

## Job name format

Worker Kubernetes Jobs are named deterministically from the job UUID
and partition index (`orchestrator/src/naming.rs`):

```text
cf-<first-8-hex-chars-of-job-uuid>-t<partition-index>
```

Example: job `9b2f0e1a-…` partition 0 → `cf-9b2f0e1a-t0`. Names are
always ≤ 63 characters, lowercase alphanumerics and dashes only.
Labels on every worker Job: `app.kubernetes.io/part-of=computeforge`,
`app.kubernetes.io/component=worker`,
`computeforge.io/algorithm=<lowercase, dashes>`,
`computeforge.io/mode=<mode>`, `computeforge.io/job-id=<job uuid>`,
`computeforge.io/task-id=<task uuid>`,
`computeforge.io/partition=<index>`. The full task spec is carried in
the `computeforge.io/task-spec` annotation as JSON, so a restarted
orchestrator can rebuild runtime state from the cluster alone.
Cancellation deletes Jobs by the `computeforge.io/job-id` label
selector.

## What is UNVERIFIED

- **No live cluster execution.** Job creation, pod log reading, real
  retries, and live cancellation have been verified only against unit
  tests with a fake client and fake logs, plus the no-cluster live path
  (`JOB_SCHEDULING` → `JOB_FAILED` with `kubernetes_unavailable`).
  End-to-end event flow through real Kubernetes Jobs is Mac-side.
- **Stream retention and dead-letter configuration** are not set
  explicitly in code; only the defaults apply. Do not assume a
  retention policy that is not in the manifests or publisher code.
- **Django's consumer ack wait** is not set explicitly (nats-py
  default), unlike the orchestrator (60 s) and telemetry (30 s).
