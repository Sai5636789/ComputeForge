"""Job tests: submission, validation, partitioning, ownership, cancel, rerun."""

import pytest
from django.test import override_settings
from rest_framework.test import APIClient

from apps.jobs.models import Job, JobEvent, OutboxEvent
from apps.jobs.partitioning import partition_samples
from test_auth import auth_client, user  # noqa: F401 - fixtures

VALID_JOB = {
    "name": "Monte Carlo Pi Estimation",
    "algorithm": "MONTE_CARLO_PI",
    "parameters": {"samples": 10_000_000, "seed": 42},
    "execution": {
        "mode": "DISTRIBUTED",
        "workers": 4,
        "threadsPerWorker": 2,
        "cpuRequestMillicores": 250,
        "cpuLimitMillicores": 1000,
        "memoryRequestMiB": 64,
        "memoryLimitMiB": 256,
        "maxRetries": 2,
        "timeoutSeconds": 300,
    },
}


def test_partitioning_preserves_samples():
    assert partition_samples(10_000_003, 4) == [2_500_001, 2_500_001, 2_500_001, 2_500_000]
    assert sum(partition_samples(10_000_003, 4)) == 10_000_003
    assert partition_samples(7, 4) == [2, 2, 2, 1]
    assert partition_samples(1, 4) == [1, 0, 0, 0]
    assert partition_samples(100, 1) == [100]


@pytest.mark.django_db
def test_submit_distributed_job_partitions_tasks(user):
    client = auth_client(user)
    response = client.post("/api/v1/jobs", VALID_JOB, format="json")
    assert response.status_code == 201, response.data
    assert response.data["status"] == "QUEUED"
    job = Job.objects.get(id=response.data["id"])
    assert job.tasks.count() == 4
    counts = list(job.tasks.order_by("partition_index").values_list("samples", flat=True))
    assert counts == [2_500_000, 2_500_000, 2_500_000, 2_500_000]
    seeds = list(job.tasks.order_by("partition_index").values_list("seed", flat=True))
    assert seeds == [42, 43, 44, 45]
    assert JobEvent.objects.filter(job=job, event_type="JOB_SUBMITTED").exists()
    assert JobEvent.objects.filter(job=job, event_type="JOB_QUEUED").exists()


@pytest.mark.django_db
def test_submit_sequential_job_has_one_task(user):
    client = auth_client(user)
    payload = dict(VALID_JOB)
    payload["execution"] = dict(VALID_JOB["execution"], mode="SEQUENTIAL", workers=1, threadsPerWorker=1)
    response = client.post("/api/v1/jobs", payload, format="json")
    assert response.status_code == 201, response.data
    assert Job.objects.get(id=response.data["id"]).tasks.count() == 1


@pytest.mark.django_db
@pytest.mark.parametrize(
    "mutate",
    [
        lambda p: p["parameters"].update(samples=0),
        lambda p: p["parameters"].update(samples=1_000_000_001),
        lambda p: p["execution"].update(workers=17),
        lambda p: p["execution"].update(workers=2, mode="SEQUENTIAL"),
        lambda p: p["execution"].update(cpuLimitMillicores=100),
        lambda p: p["execution"].update(memoryLimitMiB=32),
        lambda p: p["execution"].update(timeoutSeconds=5),
        lambda p: p.update(algorithm="UNKNOWN_ALGO"),
        lambda p: p.update(algorithm="MANDELBROT"),
    ],
)
def test_submit_rejects_invalid_payloads(user, mutate):
    import copy

    client = auth_client(user)
    payload = copy.deepcopy(VALID_JOB)
    mutate(payload)
    response = client.post("/api/v1/jobs", payload, format="json")
    assert response.status_code == 400, response.data


@pytest.mark.django_db
def test_job_list_and_detail_are_owner_scoped(user, db):
    from django.contrib.auth import get_user_model

    other = get_user_model().objects.create_user(
        username="other", email="other@computeforge.local", password="OtherPass123!"
    )
    client = auth_client(user)
    created = client.post("/api/v1/jobs", VALID_JOB, format="json")
    assert created.status_code == 201
    job_id = created.data["id"]
    assert client.get("/api/v1/jobs").data["count"] == 1
    assert client.get(f"/api/v1/jobs/{job_id}").status_code == 200
    other_client = auth_client(other, password="OtherPass123!")
    assert other_client.get("/api/v1/jobs").data["count"] == 0
    assert other_client.get(f"/api/v1/jobs/{job_id}").status_code == 404
    assert other_client.get(f"/api/v1/jobs/{job_id}/tasks").status_code == 404
    assert other_client.get(f"/api/v1/jobs/{job_id}/events").status_code == 404


@pytest.mark.django_db
def test_cancel_queued_job(user):
    client = auth_client(user)
    created = client.post("/api/v1/jobs", VALID_JOB, format="json")
    job_id = created.data["id"]
    cancelled = client.post(f"/api/v1/jobs/{job_id}/cancel", format="json")
    assert cancelled.status_code == 200
    assert cancelled.data["status"] == "CANCELLED"
    again = client.post(f"/api/v1/jobs/{job_id}/cancel", format="json")
    assert again.status_code == 409


@pytest.mark.django_db
def test_rerun_creates_new_job(user):
    client = auth_client(user)
    created = client.post("/api/v1/jobs", VALID_JOB, format="json")
    rerun = client.post(f"/api/v1/jobs/{created.data['id']}/rerun", format="json")
    assert rerun.status_code == 201
    assert rerun.data["id"] != created.data["id"]
    assert rerun.data["status"] == "QUEUED"
    assert rerun.data["parameters"] == VALID_JOB["parameters"]


@pytest.mark.django_db
def test_illegal_transition_is_rejected(user):
    from django.core.exceptions import ValidationError

    client = auth_client(user)
    created = client.post("/api/v1/jobs", VALID_JOB, format="json")
    job = Job.objects.get(id=created.data["id"])
    with pytest.raises(ValidationError):
        job.transition_to("COMPLETED")


@pytest.mark.django_db(transaction=True)
def test_failed_nats_publish_goes_to_outbox(user):
    """With NATS unreachable, submission still succeeds and is recoverable.

    Uses a real transaction so the on_commit publish actually fires.
    """
    with override_settings(NATS_URL="nats://127.0.0.1:4999"):
        client = auth_client(user)
        response = client.post("/api/v1/jobs", VALID_JOB, format="json")
        assert response.status_code == 201, response.data
        assert response.data["status"] == "QUEUED"
    assert OutboxEvent.objects.filter(status="PENDING").count() == 1


@pytest.mark.django_db
def test_job_submit_is_not_published_before_commit(user):
    """Regression: JOB_SUBMITTED must not go out before the job row
    commits, or the orchestrator's lifecycle events can arrive while the
    consumer still cannot see the job (and are then skipped as unknown).

    Under a test transaction the on_commit callback never fires, so a
    publish that ran inside the transaction would still write the
    outbox row — asserting zero rows proves it is deferred past commit.
    """
    with override_settings(NATS_URL="nats://127.0.0.1:4999"):
        client = auth_client(user)
        response = client.post("/api/v1/jobs", VALID_JOB, format="json")
        assert response.status_code == 201, response.data
        assert OutboxEvent.objects.filter(status="PENDING").count() == 0


@pytest.mark.django_db
def test_algorithms_endpoint(user):
    client = auth_client(user)
    response = client.get("/api/v1/algorithms")
    assert response.status_code == 200
    algos = {a["id"]: a for a in response.data["algorithms"]}
    assert algos["MONTE_CARLO_PI"]["available"] is True
    assert algos["MANDELBROT"]["available"] is False
