"""Result serializers and views."""

from django.shortcuts import get_object_or_404
from rest_framework import serializers
from rest_framework.decorators import api_view, permission_classes
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response

from apps.jobs.models import Job

from .models import BenchmarkRun, JobResult


class JobResultSerializer(serializers.ModelSerializer):
    class Meta:
        model = JobResult
        fields = (
            "id", "job", "estimated_pi", "absolute_error", "total_samples",
            "total_hits", "workers", "threads_per_worker",
            "compute_duration_ms", "end_to_end_duration_ms", "task_results",
            "created_at",
        )
        read_only_fields = fields


class BenchmarkRunSerializer(serializers.ModelSerializer):
    class Meta:
        model = BenchmarkRun
        fields = (
            "id", "job", "strategy", "workers", "threads_per_worker",
            "total_samples", "compute_duration_ms", "end_to_end_duration_ms",
            "throughput_samples_per_sec", "failure_count", "created_at",
        )
        read_only_fields = fields


@api_view(["GET"])
@permission_classes([IsAuthenticated])
def job_result(request, job_id):
    """GET /api/v1/jobs/{jobId}/result — 404 until the job completes."""
    job = get_object_or_404(Job, id=job_id, owner=request.user)
    result = get_object_or_404(JobResult, job=job)
    return Response(JobResultSerializer(result).data)
