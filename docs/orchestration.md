# Orchestration

The Rust orchestrator turns a submitted job into Kubernetes Jobs, watches
them, and reports the aggregated result back to the control plane. It is
the only service that talks to the cluster; Django never touches
Kubernetes, and the worker never talks to NATS.

## Flow

```
Django API --JOB_SUBMITTED--> COMPUTE_JOBS (JetStream) --> orchestrator
orchestrator --lifecycle events--> COMPUTE_EVENTS (JetStream) --> Django consumer
```

1. Django creates the job + tasks in one transaction and publishes
   `JOB_SUBMITTED` **only after the commit** (`transaction.on_commit`).
   Publishing inside the transaction was a real bug: the orchestrator
   could consume the request and emit lifecycle events for a row the
   consumer could not see yet, and the consumer then permanently skipped
   those events as "unknown job", leaving the job stuck in QUEUED.
   Regression tests in `tests/test_jobs.py` pin the ordering.
2. The orchestrator's durable pull consumer (`orchestrator-commands-submit`,
   deliver policy NEW, explicit ack, ack_wait 60s, max_deliver 5) validates
   the request against the shared contracts, cross-checks Django's task
   list against its own partitioning rule, and acks only after the job is
   durably accepted (Jobs created, or the job failed with a recorded
   reason). A re-delivery of the same `jobId` is ignored (in-memory
   registry); the job is processed exactly once per orchestrator run.
3. Admission is FIFO with hard budgets: max concurrent jobs, max active
   pods, max requested CPU/memory, per-job worker cap. A job that can
   never fit queues forever rather than being admitted and failing.
   This is a lightweight guard, not a replacement for Kubernetes
   scheduling.
4. One Kubernetes Job per logical task (`cf-<first-8-hex-of-job-uuid>-t<partition>`),
   labelled `computeforge.io/job-id` / `task-id` and annotated with the
   full task spec (`computeforge.io/task-spec`), so a restart can rebuild
   the request from the cluster alone. Specs are built from validated
   fields only — no user input ever becomes a manifest. `restartPolicy:
   Never`, `backoffLimit` = maxRetries, `activeDeadlineSeconds` =
   timeout, non-root + seccomp + dropped capabilities + read-only rootfs.
   Job creation is idempotent: an existing Job with the same name is
   reused, never duplicated.
5. The monitor polls each running Job (2s interval, bounded), reads pod
   logs, forwards PROGRESS lines with a watermark, and on Job success
   parses the C++ worker's RESULT line and validates it (samples match
   the task, hits <= samples, Pi consistent with hits/samples).
   Malformed non-RESULT lines are tolerated; a missing or invalid RESULT
   is a task failure with the real reason.
6. Aggregation sums raw hits and samples across tasks — never averages
   estimates. The first valid RESULT per task wins; duplicates are
   ignored and counted. Aggregation refuses to run while any task is
   incomplete or the totals mismatch.
7. The Django consumer (`manage.py consume_events`, durable
   `django-lifecycle`, deliver policy NEW) applies events with
   `apply_event()`: every `eventId` is recorded in `ProcessedEvent`
   first (replays return "duplicate"), only legal state transitions are
   applied (illegal/stale events are skipped and recorded, never
   overwriting a terminal state), `JOB_COMPLETED` stores the `JobResult`
   idempotently (`get_or_create`), and messages are acked only after
   being applied or recorded.

## The one retry rule

There is exactly one authoritative retry mechanism: the Kubernetes
Job's `backoffLimit`. The orchestrator never creates a second Job for a
failed task, and the monitor never re-queues one. A Job with failed pods
but no terminal `Failed` condition is still retrying, not failed —
`interpret_job_status` encodes that. A succeeded Job with a malformed or
missing RESULT is a task failure with the recorded reason, not a retry.

## Cancellation

`JOB_CANCEL_REQUESTED` (from Django's cancel endpoint) is consumed the
same way as submissions. The engine deletes Jobs by the
`computeforge.io/job-id` label — only that job's workload — and
publishes `JOB_CANCELLED`. If aggregation already started, completion
wins; if the job is unknown, Jobs are still deleted by label (in case
they exist without the registry) and the confirmation is still
published. The Django consumer routes `JOB_CANCELLED` through
`CANCELLING` (`RUNNING -> CANCELLED` is not a legal transition) and
cancels open tasks.

Completed Jobs are cleaned up by Kubernetes itself:
`ttl_seconds_after_finished: 3600` is set on every worker Job the
orchestrator builds (and on the example Job manifests), so finished
Jobs and their pods disappear an hour after completion, after the
result has been safely persisted. The monitor only deletes Jobs
explicitly on cancellation; without the TTL, completed Jobs would
accumulate in the worker namespace indefinitely (found in the final
integration audit).

## Failure modes (all recorded, never swallowed)

| Failure | Behaviour |
| --- | --- |
| No cluster (no kubeconfig / unreachable) | Job fails fast with `kubernetes_unavailable: <real reason>`; health endpoint reports `kubernetes: unavailable` |
| Worker / pod / image failure | Pod failure reason recorded on the task; Job retries per `backoffLimit` only |
| Task timeout | `activeDeadlineSeconds` kills the Job; monitor marks the task failed with the deadline reason |
| Malformed / missing RESULT | Task fails with `malformed or missing result: <reason>` |
| NATS outage | `async-nats` reconnects; durable consumers resume from their last ack (deliver NEW) |
| Orchestrator restart | Startup reconciliation rebuilds tracked jobs from cluster Jobs via the `task-spec` annotation; queued (unadmitted) jobs are lost — the queue is in-memory (known gap, see below) |
| Duplicate delivery (NATS or replay) | Ignored by the orchestrator registry; ignored by the Django consumer via `ProcessedEvent` |

## Health endpoint

`GET :8081/health` returns `status`, `nats` (ok/down), `kubernetes`
(ok/unavailable), `active_jobs`, `tracked_jobs`, and admission counters.
The Deployment probes it for liveness and readiness. The endpoint is
hand-rolled (no HTTP framework) so the binary has no extra server
dependency.

## Deployment

`infrastructure/kubernetes/orchestrator.yaml`: Deployment (1 replica),
dedicated ServiceAccount `orchestrator`, least-privilege Role restricted
to the `computeforge-workers` namespace — create/read/watch Jobs, read
pods/logs, delete owned Jobs. No cluster-admin. Resource requests/limits
and the health probes are in the manifest; configuration is by
environment (`NATS_URL`, `WORKER_NAMESPACE`, `WORKER_IMAGE`,
`MAX_CONCURRENT_JOBS`, `MAX_ACTIVE_PODS`, `MAX_CPU_MILLICORES`,
`MAX_MEMORY_MIB`, `HEALTH_PORT`).

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `NATS_URL` | `nats://127.0.0.1:4222` | NATS server |
| `WORKER_NAMESPACE` | `computeforge-workers` | Namespace Jobs are created in |
| `WORKER_IMAGE` | `computeforge/worker:latest` | C++ worker image |
| `MAX_CONCURRENT_JOBS` | `4` | Admission: running jobs |
| `MAX_ACTIVE_PODS` | `16` | Admission: active pods |
| `MAX_CPU_MILLICORES` | `8000` | Admission: requested CPU budget |
| `MAX_MEMORY_MIB` | `8192` | Admission: requested memory budget |
| `HEALTH_PORT` | `8081` | Health endpoint port |
| `POLL_INTERVAL_SECS` | `2` | Monitor poll interval |

## Known gaps

- **Queued jobs are lost on orchestrator crash.** The FIFO queue is
  in-memory; a job that has been acked as "registered" but not yet
  admitted disappears if the process dies before admission. Admitted
  jobs survive (reconciliation rebuilds them from the cluster). A
  durable queue (persist the queued request, or ack only after
  admission) is the fix; it is deferred to the final integration pass.
- **No live cluster verification.** Everything past the Kubernetes
  boundary — Job creation, pod execution, log reading, real retries —
  is verified only by unit tests against the pure Job-spec builder and
  fake-log parsing. Live execution must be verified on a Mac cluster.
- **Bounded polling, not watches.** The monitor polls every 2s. Watches
  would cut latency and API load; polling was chosen for the MVP because
  it has no reconnection state to get wrong.
- **The consumer's unknown-job skip is permanent.** An event for a job
  that does not exist is recorded as processed and acked. That is
  correct now that Django publishes only after commit, but it means a
  future producer bug that publishes early would silently lose events
  instead of failing loudly.
