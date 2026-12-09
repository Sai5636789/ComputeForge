"""Lifecycle consumer tests: transitions, idempotency, terminal safety.

apply_event is tested directly (no NATS needed); the NATS loop is
exercised live by the integration check, not here.
"""

import uuid

import pytest
from django.core.exceptions import ValidationError

from apps.jobs.lifecycle import apply_event
from apps.jobs.models import Job, JobEvent, JobTask, ProcessedEvent
from apps.results.models import JobResult
from test_auth import auth_client, user  # noqa: F401 - fixtures
from test_jobs import VALID_JOB


def make_job(user, mode="DISTRIBUTED", workers=2, samples=1_000_000):
    """Create a job via the API so tasks + local events exist."""
    client = auth_client(user)
    payload = dict(VALID_JOB)
    payload["parameters"] = {"samples": samples, "seed": 42}
    payload["execution"] = dict(
        VALID_JOB["execution"], mode=mode, workers=workers, threadsPerWorker=1
    )
    response = client.post("/api/v1/jobs", payload, format="json")
    assert response.status_code == 201, response.data
    return Job.objects.get(id=response.data["id"])


def envelope(event_type, job, payload=None, task=None, sequence=0):
    return {
        "schemaVersion": 1,
        "eventId": str(uuid.uuid4()),
        "eventType": event_type,
        "jobId": str(job.id),
        "taskId": str(task.id) if task else None,
        "sequence": sequence,
        "timestamp": "2026-12-08T00:00:00Z",
        "source": "orchestrator",
        "payload": payload or {},
    }


def result_payload(samples=1_000_000, hits=785_398):
    return {
        "estimatedPi": 4.0 * hits / samples,
        "absoluteError": 0.0002,
        "totalSamples": samples,
        "totalHits": hits,
        "workers": 2,
        "threadsPerWorker": 1,
        "computeDurationMs": 120,
        "endToEndDurationMs": 900,
        "taskResults": [],
    }


@pytest.mark.django_db
def test_happy_path_to_completion(user):
    job = make_job(user)
    task0, task1 = list(job.tasks.order_by("partition_index"))
    assert apply_event(envelope("JOB_SCHEDULING", job)) == "applied"
    assert apply_event(envelope("JOB_STARTED", job)) == "applied"
    assert apply_event(envelope("TASK_CREATED", job, {"k8sJobName": "cf-abc-t0"}, task0)) == "applied"
    assert apply_event(envelope("TASK_STARTED", job, {}, task0)) == "applied"
    assert apply_event(envelope("TASK_PROGRESS", job, {"overallProgress": 50.0}, task0)) == "applied"
    job.refresh_from_db()
    assert job.progress == 50.0
    assert apply_event(envelope("TASK_COMPLETED", job, {"overallProgress": 50.0}, task0)) == "applied"
    assert apply_event(envelope("TASK_CREATED", job, {"k8sJobName": "cf-abc-t1"}, task1)) == "applied"
    assert apply_event(envelope("TASK_STARTED", job, {}, task1)) == "applied"
    assert apply_event(envelope("TASK_COMPLETED", job, {"overallProgress": 100.0}, task1)) == "applied"
    assert apply_event(envelope("JOB_AGGREGATING", job)) == "applied"
    assert apply_event(envelope("JOB_COMPLETED", job, result_payload())) == "applied"

    job.refresh_from_db()
    assert job.status == "COMPLETED"
    assert job.progress == 100.0
    assert job.result is not None
    assert job.result.total_samples == 1_000_000
    assert job.result.total_hits == 785_398
    assert job.tasks.filter(status="SUCCEEDED").count() == 2
    assert JobEvent.objects.filter(job=job, event_type="JOB_COMPLETED").count() == 1


@pytest.mark.django_db
def test_replay_is_idempotent(user):
    job = make_job(user)
    event = envelope("JOB_SCHEDULING", job)
    assert apply_event(event) == "applied"
    assert apply_event(event) == "duplicate"
    assert JobEvent.objects.filter(job=job, event_type="JOB_SCHEDULING").count() == 1
    assert ProcessedEvent.objects.filter(event_id=event["eventId"]).count() == 1


@pytest.mark.django_db
def test_completion_result_is_stored_once(user):
    job = make_job(user)
    for t in job.tasks.all():
        t.status = "SUCCEEDED"
        t.save(update_fields=["status"])
    job.status = "AGGREGATING"
    job.save(update_fields=["status"])
    first = envelope("JOB_COMPLETED", job, result_payload())
    second = envelope("JOB_COMPLETED", job, result_payload())
    assert apply_event(first) == "applied"
    # A second JOB_COMPLETED (different event id) hits the terminal
    # guard and is skipped, not stored twice.
    assert apply_event(second).startswith("skipped")
    assert JobResult.objects.filter(job=job).count() == 1


@pytest.mark.django_db
def test_illegal_transition_is_skipped_not_applied(user):
    job = make_job(user)  # QUEUED
    outcome = apply_event(envelope("JOB_COMPLETED", job, result_payload()))
    assert outcome.startswith("skipped")
    job.refresh_from_db()
    assert job.status == "QUEUED"
    assert JobResult.objects.filter(job=job).count() == 0


@pytest.mark.django_db
def test_terminal_state_is_never_overwritten(user):
    job = make_job(user)
    for t in job.tasks.all():
        t.status = "SUCCEEDED"
        t.save(update_fields=["status"])
    job.status = "AGGREGATING"
    job.save(update_fields=["status"])
    assert apply_event(envelope("JOB_COMPLETED", job, result_payload())) == "applied"
    # A late failure must not overwrite COMPLETED.
    outcome = apply_event(envelope("JOB_FAILED", job, {"reason": "late failure"}))
    assert outcome.startswith("skipped")
    job.refresh_from_db()
    assert job.status == "COMPLETED"
    assert job.failure_reason == ""


@pytest.mark.django_db
def test_job_failed_records_reason_and_task(user):
    job = make_job(user)
    task0 = job.tasks.order_by("partition_index").first()
    apply_event(envelope("JOB_SCHEDULING", job))
    apply_event(envelope("JOB_STARTED", job))
    apply_event(envelope("TASK_CREATED", job, {}, task0))
    apply_event(envelope("TASK_STARTED", job, {}, task0))
    assert apply_event(envelope("TASK_FAILED", job, {"reason": "pod crash"}, task0)) == "applied"
    assert apply_event(envelope("JOB_FAILED", job, {"reason": "task 0 failed"})) == "applied"
    job.refresh_from_db()
    task0.refresh_from_db()
    assert job.status == "FAILED"
    assert job.failure_reason == "task 0 failed"
    assert task0.status == "FAILED"
    assert task0.error_message == "pod crash"


@pytest.mark.django_db
def test_job_cancelled_cancels_open_tasks(user):
    job = make_job(user)
    task0, task1 = list(job.tasks.order_by("partition_index"))
    apply_event(envelope("JOB_SCHEDULING", job))
    apply_event(envelope("JOB_STARTED", job))
    apply_event(envelope("TASK_CREATED", job, {}, task0))
    apply_event(envelope("TASK_STARTED", job, {}, task0))
    assert apply_event(envelope("JOB_CANCELLED", job, {"reason": "cancel requested"})) == "applied"
    job.refresh_from_db()
    task0.refresh_from_db()
    task1.refresh_from_db()
    assert job.status == "CANCELLED"
    assert task0.status == "CANCELLED"
    assert task1.status == "CANCELLED"  # was still PENDING


@pytest.mark.django_db
def test_unknown_job_and_unknown_task_are_skipped(user):
    job = make_job(user)
    missing = envelope("JOB_SCHEDULING", job)
    missing["jobId"] = str(uuid.uuid4())
    assert apply_event(missing).startswith("skipped")

    task0 = job.tasks.order_by("partition_index").first()
    apply_event(envelope("JOB_SCHEDULING", job))
    bad_task = envelope("TASK_STARTED", job, {}, task0)
    bad_task["taskId"] = str(uuid.uuid4())
    assert apply_event(bad_task).startswith("skipped")
    task0.refresh_from_db()
    assert task0.status == "PENDING"


@pytest.mark.django_db
def test_malformed_envelope_raises(user):
    job = make_job(user)
    with pytest.raises(ValidationError):
        apply_event({"eventType": "JOB_SCHEDULING"})
    with pytest.raises(ValidationError):
        apply_event({"eventId": "not-a-uuid", "jobId": str(job.id), "eventType": "JOB_SCHEDULING"})
