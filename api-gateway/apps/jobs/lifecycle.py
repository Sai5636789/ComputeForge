"""Apply orchestrator lifecycle events to authoritative job records.

The Django lifecycle consumer (management command `consume_events`)
calls `apply_event` for each message from the COMPUTE_EVENTS stream.
Rules, mirroring the Rust orchestrator's contract:

- Every event is applied at most once: the event_id is recorded in
  `ProcessedEvent` first, and replays return "duplicate".
- Only legal state transitions are applied. A stale or out-of-order
  event (e.g. JOB_CANCELLED for an already COMPLETED job) is skipped
  and recorded as processed — it is never allowed to overwrite a
  terminal state, and it never blocks the consumer.
- JOB_COMPLETED stores the aggregated JobResult idempotently
  (get_or_create on the job); a replay never creates a second result.
- Job progress is stored on the 0-100 scale the frontend renders.
"""

import logging
import uuid
from datetime import datetime, timezone

from django.core.exceptions import ValidationError
from django.db import transaction

from apps.jobs.models import Job, JobEvent, JobTask, ProcessedEvent
from apps.results.models import JobResult

logger = logging.getLogger(__name__)

# Events the API already records locally; the consumer sees them only if
# they are ever replayed onto the events stream.
IGNORED_TYPES = {"JOB_SUBMITTED", "JOB_QUEUED", "JOB_CANCEL_REQUESTED"}


def _parse_uuid(value, field):
    try:
        return uuid.UUID(str(value))
    except (ValueError, AttributeError, TypeError) as exc:
        raise ValidationError(f"invalid {field}: {value!r}") from exc


def apply_event(event):
    """Apply one lifecycle event dict. Returns a short outcome string.

    Returns "applied", "duplicate", or "skipped: <reason>". Raises only
    on unexpected errors (database failure, malformed envelope) — the
    caller must NOT ack in that case, so the message redelivers.
    """
    event_id = _parse_uuid(event.get("eventId"), "eventId")
    job_id = _parse_uuid(event.get("jobId"), "jobId")
    event_type = event.get("eventType")
    payload = event.get("payload") or {}
    if not isinstance(payload, dict):
        raise ValidationError("payload must be an object")
    if not event_type:
        raise ValidationError("eventType is required")

    if ProcessedEvent.objects.filter(event_id=event_id).exists():
        return "duplicate"

    try:
        job = Job.objects.get(id=job_id)
    except Job.DoesNotExist:
        ProcessedEvent.objects.create(event_id=event_id, job=None)
        logger.warning("lifecycle event %s for unknown job %s", event_type, job_id)
        return "skipped: unknown job"

    task = None
    task_id = event.get("taskId")
    if task_id is not None:
        task = job.tasks.filter(id=_parse_uuid(task_id, "taskId")).first()

    if event_type in IGNORED_TYPES:
        ProcessedEvent.objects.create(event_id=event_id, job=job)
        return "skipped: already recorded by the API"

    try:
        with transaction.atomic():
            _dispatch(job, task, event_type, payload)
            JobEvent.objects.get_or_create(
                event_id=event_id,
                defaults={
                    "job": job,
                    "task": task,
                    "event_type": event_type,
                    "sequence": _sequence(event, job),
                    "source": event.get("source", "orchestrator"),
                    "payload": payload,
                },
            )
    except ValidationError as exc:
        # Stale or out-of-order event: record it as processed so replays
        # do not spin, but do not apply it.
        ProcessedEvent.objects.create(event_id=event_id, job=job)
        logger.warning(
            "skipping lifecycle event %s for job %s: %s", event_type, job_id, exc
        )
        return f"skipped: {exc}"

    ProcessedEvent.objects.create(event_id=event_id, job=job)
    return "applied"


def _sequence(event, job):
    """Sequence from the event when present, else next local sequence."""
    seq = event.get("sequence")
    if isinstance(seq, int) and seq >= 0:
        return seq
    return job.events.count()


def _dispatch(job, task, event_type, payload):
    """Apply the state transition for one event type."""
    if event_type == "JOB_SCHEDULING":
        job.transition_to("SCHEDULING")
    elif event_type == "JOB_STARTED":
        job.transition_to("RUNNING")
        if job.started_at is None:
            job.started_at = datetime.now(timezone.utc)
            job.save(update_fields=["started_at"])
    elif event_type == "TASK_CREATED":
        _require_task(task, event_type)
        task.transition_to("SUBMITTED")
        k8s_name = payload.get("k8sJobName")
        if k8s_name:
            task.k8s_job_name = k8s_name
            task.save(update_fields=["k8s_job_name"])
    elif event_type == "TASK_STARTED":
        _require_task(task, event_type)
        task.transition_to("RUNNING")
        if task.started_at is None:
            task.started_at = datetime.now(timezone.utc)
            task.save(update_fields=["started_at"])
    elif event_type == "TASK_PROGRESS":
        _apply_progress(job, payload)
    elif event_type == "TASK_COMPLETED":
        _require_task(task, event_type)
        task.transition_to("SUCCEEDED")
        task.completed_at = datetime.now(timezone.utc)
        task.save(update_fields=["completed_at"])
        _apply_progress(job, payload)
    elif event_type == "TASK_FAILED":
        _require_task(task, event_type)
        task.transition_to("FAILED")
        task.error_message = str(payload.get("reason", ""))
        task.completed_at = datetime.now(timezone.utc)
        task.save(update_fields=["error_message", "completed_at"])
    elif event_type == "TASK_RETRYING":
        _require_task(task, event_type)
        task.transition_to("RETRYING")
        attempt = payload.get("attempt")
        if isinstance(attempt, int):
            task.attempt = attempt
            task.save(update_fields=["attempt"])
    elif event_type == "JOB_AGGREGATING":
        job.transition_to("AGGREGATING")
    elif event_type == "JOB_COMPLETED":
        _apply_completion(job, payload)
    elif event_type == "JOB_FAILED":
        job.transition_to("FAILED")
        job.failure_reason = str(payload.get("reason", ""))
        job.completed_at = datetime.now(timezone.utc)
        job.save(update_fields=["failure_reason", "completed_at"])
    elif event_type == "JOB_CANCELLED":
        # Route through CANCELLING: RUNNING -> CANCELLED is not a legal
        # transition, and the machine must stay explicit. A job that is
        # already CANCELLED raises here and is skipped (idempotent).
        if job.status in ("QUEUED", "SCHEDULING", "RUNNING", "AGGREGATING"):
            job.transition_to("CANCELLING")
        job.transition_to("CANCELLED")
        job.completed_at = datetime.now(timezone.utc)
        job.save(update_fields=["completed_at"])
        _cancel_open_tasks(job)
    elif event_type == "JOB_TIMED_OUT":
        job.transition_to("TIMED_OUT")
        job.failure_reason = str(payload.get("reason", ""))
        job.completed_at = datetime.now(timezone.utc)
        job.save(update_fields=["failure_reason", "completed_at"])
    elif event_type == "ALERT_CREATED":
        # Alerts are logged, not persisted: the optional alerts table is
        # out of scope for this milestone (Day 4 surfaces them live).
        logger.warning(
            "alert for job %s: %s", job.id, payload.get("message", payload)
        )
    else:
        raise ValidationError(f"unknown event type: {event_type}")


def _require_task(task, event_type):
    if task is None:
        raise ValidationError(f"{event_type} references an unknown task")


def _apply_progress(job, payload):
    """Store overall progress (0-100 scale, as the frontend renders)."""
    progress = payload.get("overallProgress")
    if isinstance(progress, (int, float)) and not isinstance(progress, bool):
        job.progress = max(0.0, min(100.0, float(progress)))
        job.save(update_fields=["progress"])


def _apply_completion(job, payload):
    """AGGREGATING -> COMPLETED, storing the aggregated result once."""
    job.transition_to("COMPLETED")
    result, _ = JobResult.objects.get_or_create(
        job=job,
        defaults={
            "estimated_pi": float(payload["estimatedPi"]),
            "absolute_error": float(payload["absoluteError"]),
            "total_samples": int(payload["totalSamples"]),
            "total_hits": int(payload["totalHits"]),
            "workers": int(payload["workers"]),
            "threads_per_worker": int(payload["threadsPerWorker"]),
            "compute_duration_ms": int(payload["computeDurationMs"]),
            "end_to_end_duration_ms": int(payload["endToEndDurationMs"]),
            "task_results": payload.get("taskResults", []),
        },
    )
    job.result = result
    job.completed_at = datetime.now(timezone.utc)
    job.save(update_fields=["result", "completed_at"])


def _cancel_open_tasks(job):
    """Mark every non-terminal task CANCELLED (best effort, per task)."""
    for task in job.tasks.all():
        if task.status in ("PENDING", "SUBMITTED", "RUNNING", "RETRYING"):
            try:
                task.transition_to("CANCELLED")
            except ValidationError:
                continue
