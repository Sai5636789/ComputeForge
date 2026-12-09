"""Job views: submit, list, detail, cancel, rerun, tasks, events.

Django is the authoritative source for job records. Submission validates,
persists the job and its partitioned tasks, records local lifecycle
events, and publishes a durable JOB_SUBMITTED request to NATS JetStream.
If publishing fails the request is kept in the outbox for reconciliation
— jobs are never silently lost.
"""

import logging

from django.conf import settings
from django.db import transaction
from django.shortcuts import get_object_or_404
from rest_framework import status, viewsets
from rest_framework.decorators import action
from rest_framework.response import Response

from apps.events.nats_client import build_event, publish_event
from apps.jobs.models import Job, JobEvent, JobTask, OutboxEvent, TERMINAL_JOB_STATUSES
from apps.jobs.partitioning import partition_samples, partition_seed
from apps.jobs.serializers import (
    JobEventSerializer,
    JobSerializer,
    JobTaskSerializer,
)
from apps.jobs.validation import validate_job_payload

logger = logging.getLogger(__name__)


def record_event(job, event_type, payload, task=None, source="django"):
    """Persist a local lifecycle event row (idempotent by event_id)."""
    event = build_event(event_type, job.id, payload, task_id=getattr(task, "id", None), source=source)
    JobEvent.objects.create(
        job=job,
        task=task,
        event_id=event["eventId"],
        event_type=event_type,
        sequence=job.events.count(),
        source=source,
        payload=payload,
    )
    return event


def publish_or_outbox(subject, event, job):
    """Publish to JetStream; on failure persist an outbox row for retry."""
    try:
        publish_event(subject, event)
        return True
    except Exception as exc:  # noqa: BLE001 - publication must never lose the job
        logger.warning("NATS publish failed, queuing outbox: %s", exc)
        OutboxEvent.objects.create(
            subject=subject, payload=event, status="PENDING", last_error=str(exc)
        )
        return False


def create_tasks(job):
    """Partition the workload into tasks (SEQUENTIAL/MULTITHREADED: 1)."""
    execution = job.execution
    mode = execution["mode"]
    total_samples = job.parameters["samples"]
    base_seed = job.parameters["seed"]
    workers = 1 if mode in ("SEQUENTIAL", "MULTITHREADED") else execution["workers"]
    counts = partition_samples(total_samples, workers)
    tasks = [
        JobTask.objects.create(
            job=job,
            partition_index=i,
            samples=count,
            seed=partition_seed(base_seed, i),
        )
        for i, count in enumerate(counts)
    ]
    return tasks


class JobViewSet(viewsets.ModelViewSet):
    serializer_class = JobSerializer

    def get_queryset(self):
        qs = Job.objects.filter(owner=self.request.user).prefetch_related("tasks")
        status_filter = self.request.query_params.get("status")
        if status_filter:
            qs = qs.filter(status=status_filter.upper())
        search = self.request.query_params.get("search")
        if search:
            qs = qs.filter(name__icontains=search)
        return qs

    def create(self, request):
        cleaned = validate_job_payload(request.data, settings.JOB_LIMITS)
        with transaction.atomic():
            job = Job.objects.create(
                owner=request.user,
                name=cleaned["name"],
                algorithm=cleaned["algorithm"],
                parameters=cleaned["parameters"],
                execution=cleaned["execution"],
            )
            tasks = create_tasks(job)
            record_event(job, "JOB_SUBMITTED", {
                "name": job.name,
                "algorithm": job.algorithm,
                "parameters": job.parameters,
                "execution": job.execution,
                "taskCount": len(tasks),
            })
            event = build_event("JOB_SUBMITTED", job.id, {
                "name": job.name,
                "algorithm": job.algorithm,
                "parameters": job.parameters,
                "execution": job.execution,
                "tasks": [
                    {
                        "taskId": str(t.id),
                        "partitionIndex": t.partition_index,
                        "samples": t.samples,
                        "seed": t.seed,
                    }
                    for t in tasks
                ],
            })
            # Publish only AFTER the job row commits. Publishing inside
            # the transaction lets the orchestrator consume JOB_SUBMITTED
            # and emit lifecycle events for a row the consumer cannot see
            # yet; the consumer then permanently skips those events as
            # "unknown job" and the job stalls in QUEUED forever.
            transaction.on_commit(
                lambda: publish_or_outbox(
                    settings.NATS_SUBJECT_JOB_SUBMIT, event, job
                )
            )
            job.transition_to("QUEUED")
            record_event(job, "JOB_QUEUED", {"taskCount": len(tasks)})
        return Response(JobSerializer(job).data, status=status.HTTP_201_CREATED)

    @action(detail=False, methods=["get"], url_path="dashboard/stats")
    def dashboard_stats(self, request):
        qs = Job.objects.filter(owner=request.user)
        return Response({
            "total_jobs": qs.count(),
            "running_jobs": qs.filter(status="RUNNING").count(),
            "queued_jobs": qs.filter(status__in=["CREATED", "QUEUED", "SCHEDULING"]).count(),
            "completed_jobs": qs.filter(status="COMPLETED").count(),
            "failed_jobs": qs.filter(status__in=["FAILED", "TIMED_OUT"]).count(),
        })

    @action(detail=True, methods=["post"])
    def cancel(self, request, pk=None):
        job = self.get_object()
        if job.status in TERMINAL_JOB_STATUSES:
            return Response(
                {"error": {"code": "conflict", "message": f"Job is already {job.status}."}},
                status=status.HTTP_409_CONFLICT,
            )
        job.transition_to("CANCELLING")
        event = build_event("JOB_CANCEL_REQUESTED", job.id, {"reason": "user requested"})
        publish_or_outbox(settings.NATS_SUBJECT_JOB_CANCEL, event, job)
        # Day 1: no Kubernetes Jobs exist yet, so cancellation completes
        # immediately. The orchestrator owns live cancellation from Day 3.
        job.transition_to("CANCELLED")
        record_event(job, "JOB_CANCELLED", {"reason": "user requested"})
        return Response(JobSerializer(job).data)

    @action(detail=True, methods=["post"])
    def rerun(self, request, pk=None):
        source = self.get_object()
        with transaction.atomic():
            job = Job.objects.create(
                owner=request.user,
                name=source.name,
                algorithm=source.algorithm,
                parameters=source.parameters,
                execution=source.execution,
            )
            tasks = create_tasks(job)
            record_event(job, "JOB_SUBMITTED", {
                "name": job.name,
                "algorithm": job.algorithm,
                "parameters": job.parameters,
                "execution": job.execution,
                "taskCount": len(tasks),
                "rerunOf": str(source.id),
            })
            event = build_event("JOB_SUBMITTED", job.id, {
                "name": job.name,
                "algorithm": job.algorithm,
                "parameters": job.parameters,
                "execution": job.execution,
                "tasks": [
                    {
                        "taskId": str(t.id),
                        "partitionIndex": t.partition_index,
                        "samples": t.samples,
                        "seed": t.seed,
                    }
                    for t in tasks
                ],
            })
            # Same commit ordering as create(): publish only after the
            # new job row commits, or the orchestrator's lifecycle events
            # can arrive before the consumer can see the job.
            transaction.on_commit(
                lambda: publish_or_outbox(
                    settings.NATS_SUBJECT_JOB_SUBMIT, event, job
                )
            )
            job.transition_to("QUEUED")
            record_event(job, "JOB_QUEUED", {"taskCount": len(tasks)})
        return Response(JobSerializer(job).data, status=status.HTTP_201_CREATED)

    @action(detail=True, methods=["get"])
    def tasks(self, request, pk=None):
        job = self.get_object()
        serializer = JobTaskSerializer(job.tasks.all(), many=True)
        return Response(serializer.data)

    @action(detail=True, methods=["get"])
    def events(self, request, pk=None):
        job = self.get_object()
        serializer = JobEventSerializer(job.events.all(), many=True)
        return Response(serializer.data)
