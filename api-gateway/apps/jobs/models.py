"""Job, task, attempt, event, and outbox models.

Django is the authoritative source for application-level job records.
State transitions are explicit; terminal states can never be overwritten
by stale events.
"""

import uuid

from django.conf import settings
from django.core.exceptions import ValidationError
from django.db import models

JOB_STATUSES = [
    "CREATED", "QUEUED", "SCHEDULING", "RUNNING", "AGGREGATING",
    "COMPLETED", "FAILED", "CANCELLING", "CANCELLED", "TIMED_OUT",
]
TASK_STATUSES = [
    "PENDING", "SUBMITTED", "RUNNING", "SUCCEEDED", "FAILED",
    "RETRYING", "CANCELLED",
]
TERMINAL_JOB_STATUSES = {"COMPLETED", "FAILED", "CANCELLED", "TIMED_OUT"}

JOB_TRANSITIONS = {
    "CREATED": {"QUEUED", "FAILED", "CANCELLED"},
    "QUEUED": {"SCHEDULING", "CANCELLING", "FAILED"},
    "SCHEDULING": {"RUNNING", "CANCELLING", "FAILED", "TIMED_OUT"},
    "RUNNING": {"AGGREGATING", "CANCELLING", "FAILED", "TIMED_OUT"},
    "AGGREGATING": {"COMPLETED", "FAILED", "CANCELLING"},
    "CANCELLING": {"CANCELLED", "FAILED"},
    "COMPLETED": set(),
    "FAILED": set(),
    "CANCELLED": set(),
    "TIMED_OUT": set(),
}

TASK_TRANSITIONS = {
    "PENDING": {"SUBMITTED", "CANCELLED"},
    "SUBMITTED": {"RUNNING", "FAILED", "CANCELLED"},
    "RUNNING": {"SUCCEEDED", "FAILED", "RETRYING", "CANCELLED"},
    "RETRYING": {"SUBMITTED", "FAILED", "CANCELLED"},
    "SUCCEEDED": set(),
    "FAILED": set(),
    "CANCELLED": set(),
}


class Job(models.Model):
    id = models.UUIDField(primary_key=True, default=uuid.uuid4, editable=False)
    owner = models.ForeignKey(
        settings.AUTH_USER_MODEL, on_delete=models.CASCADE, related_name="jobs"
    )
    name = models.CharField(max_length=128)
    algorithm = models.CharField(max_length=32)
    parameters = models.JSONField(default=dict)
    execution = models.JSONField(default=dict)
    status = models.CharField(max_length=16, default="CREATED")
    progress = models.FloatField(default=0.0)
    created_at = models.DateTimeField(auto_now_add=True)
    started_at = models.DateTimeField(null=True, blank=True)
    completed_at = models.DateTimeField(null=True, blank=True)
    failure_reason = models.TextField(blank=True, default="")
    revision = models.PositiveIntegerField(default=0)
    result = models.ForeignKey(
        "results.JobResult",
        null=True,
        blank=True,
        on_delete=models.SET_NULL,
        related_name="job_ref",
    )

    class Meta:
        db_table = "jobs"
        ordering = ["-created_at"]
        indexes = [
            models.Index(fields=["owner", "-created_at"]),
            models.Index(fields=["status"]),
        ]

    def __str__(self):
        return f"{self.name} ({self.status})"

    def transition_to(self, new_status):
        """Move to a new status if the transition is permitted."""
        if new_status not in JOB_TRANSITIONS[self.status]:
            raise ValidationError(
                f"Illegal job transition {self.status} -> {new_status}"
            )
        self.status = new_status
        self.revision += 1
        self.save(update_fields=["status", "revision"])


class JobTask(models.Model):
    id = models.UUIDField(primary_key=True, default=uuid.uuid4, editable=False)
    job = models.ForeignKey(Job, on_delete=models.CASCADE, related_name="tasks")
    partition_index = models.PositiveIntegerField()
    samples = models.PositiveBigIntegerField()
    seed = models.PositiveBigIntegerField()
    status = models.CharField(max_length=16, default="PENDING")
    attempt = models.PositiveIntegerField(default=1)
    k8s_job_name = models.CharField(max_length=253, blank=True, default="")
    pod_name = models.CharField(max_length=253, blank=True, default="")
    started_at = models.DateTimeField(null=True, blank=True)
    completed_at = models.DateTimeField(null=True, blank=True)
    error_message = models.TextField(blank=True, default="")

    class Meta:
        db_table = "job_tasks"
        ordering = ["partition_index"]
        unique_together = [("job", "partition_index")]
        indexes = [models.Index(fields=["job", "status"])]

    def __str__(self):
        return f"task {self.partition_index} of {self.job_id}"

    def transition_to(self, new_status):
        if new_status not in TASK_TRANSITIONS[self.status]:
            raise ValidationError(
                f"Illegal task transition {self.status} -> {new_status}"
            )
        self.status = new_status
        self.save(update_fields=["status"])


class JobAttempt(models.Model):
    id = models.UUIDField(primary_key=True, default=uuid.uuid4, editable=False)
    task = models.ForeignKey(
        JobTask, on_delete=models.CASCADE, related_name="attempts"
    )
    attempt_number = models.PositiveIntegerField()
    started_at = models.DateTimeField(auto_now_add=True)
    ended_at = models.DateTimeField(null=True, blank=True)
    exit_code = models.IntegerField(null=True, blank=True)
    message = models.TextField(blank=True, default="")

    class Meta:
        db_table = "job_attempts"
        unique_together = [("task", "attempt_number")]
        ordering = ["attempt_number"]


class JobEvent(models.Model):
    id = models.UUIDField(primary_key=True, default=uuid.uuid4, editable=False)
    job = models.ForeignKey(Job, on_delete=models.CASCADE, related_name="events")
    task = models.ForeignKey(
        JobTask, null=True, blank=True, on_delete=models.SET_NULL, related_name="events"
    )
    event_id = models.UUIDField(unique=True, default=uuid.uuid4)
    event_type = models.CharField(max_length=32)
    sequence = models.PositiveIntegerField(default=0)
    source = models.CharField(max_length=32, default="django")
    payload = models.JSONField(default=dict)
    created_at = models.DateTimeField(auto_now_add=True)

    class Meta:
        db_table = "job_events"
        ordering = ["created_at", "sequence"]
        indexes = [
            models.Index(fields=["job", "created_at"]),
            models.Index(fields=["event_id"]),
        ]


class ProcessedEvent(models.Model):
    """Ids of events already applied, so replays are idempotent."""

    event_id = models.UUIDField(primary_key=True)
    job = models.ForeignKey(
        Job, null=True, blank=True, on_delete=models.CASCADE
    )
    processed_at = models.DateTimeField(auto_now_add=True)

    class Meta:
        db_table = "processed_events"


class OutboxEvent(models.Model):
    """Durable unpublished publications, for reconciliation."""

    STATUS_CHOICES = [
        ("PENDING", "Pending"),
        ("SENT", "Sent"),
        ("FAILED", "Failed"),
    ]

    id = models.UUIDField(primary_key=True, default=uuid.uuid4, editable=False)
    subject = models.CharField(max_length=128)
    payload = models.JSONField(default=dict)
    status = models.CharField(max_length=16, choices=STATUS_CHOICES, default="PENDING")
    attempts = models.PositiveIntegerField(default=0)
    last_error = models.TextField(blank=True, default="")
    created_at = models.DateTimeField(auto_now_add=True)
    updated_at = models.DateTimeField(auto_now=True)

    class Meta:
        db_table = "outbox_events"
        ordering = ["created_at"]
        indexes = [models.Index(fields=["status", "created_at"])]
