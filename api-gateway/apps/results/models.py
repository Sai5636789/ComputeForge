"""Persistent computational results.

A JobResult is created once, by the orchestrator's aggregation, and
linked to the job. Aggregation sums raw hit/sample counts — worker
estimates are never averaged.
"""

import uuid

from django.db import models


class JobResult(models.Model):
    id = models.UUIDField(primary_key=True, default=uuid.uuid4, editable=False)
    job = models.OneToOneField(
        "jobs.Job", on_delete=models.CASCADE, related_name="result_record"
    )
    estimated_pi = models.FloatField()
    absolute_error = models.FloatField()
    total_samples = models.PositiveBigIntegerField()
    total_hits = models.PositiveBigIntegerField()
    workers = models.PositiveIntegerField()
    threads_per_worker = models.PositiveIntegerField()
    compute_duration_ms = models.PositiveIntegerField()
    end_to_end_duration_ms = models.PositiveIntegerField()
    task_results = models.JSONField(default=list)
    created_at = models.DateTimeField(auto_now_add=True)

    class Meta:
        db_table = "job_results"


class BenchmarkRun(models.Model):
    """One measured execution for a strategy comparison (Day 5)."""

    id = models.UUIDField(primary_key=True, default=uuid.uuid4, editable=False)
    job = models.ForeignKey(
        "jobs.Job", on_delete=models.CASCADE, related_name="benchmark_runs"
    )
    strategy = models.CharField(max_length=32)
    workers = models.PositiveIntegerField()
    threads_per_worker = models.PositiveIntegerField()
    total_samples = models.PositiveBigIntegerField()
    compute_duration_ms = models.PositiveIntegerField()
    end_to_end_duration_ms = models.PositiveIntegerField()
    throughput_samples_per_sec = models.FloatField()
    failure_count = models.PositiveIntegerField(default=0)
    created_at = models.DateTimeField(auto_now_add=True)

    class Meta:
        db_table = "benchmark_runs"
        ordering = ["-created_at"]
