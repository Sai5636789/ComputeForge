"""Job, task, and event serializers."""

from rest_framework import serializers

from .models import Job, JobAttempt, JobEvent, JobTask


class JobTaskSerializer(serializers.ModelSerializer):
    class Meta:
        model = JobTask
        fields = (
            "id", "job", "partition_index", "samples", "seed", "status",
            "attempt", "k8s_job_name", "pod_name", "started_at",
            "completed_at", "error_message",
        )
        read_only_fields = fields


class JobAttemptSerializer(serializers.ModelSerializer):
    class Meta:
        model = JobAttempt
        fields = (
            "id", "task", "attempt_number", "started_at", "ended_at",
            "exit_code", "message",
        )
        read_only_fields = fields


class JobEventSerializer(serializers.ModelSerializer):
    class Meta:
        model = JobEvent
        fields = (
            "id", "job", "task", "event_id", "event_type", "sequence",
            "source", "payload", "created_at",
        )
        read_only_fields = fields


class JobSerializer(serializers.ModelSerializer):
    task_count = serializers.SerializerMethodField()

    def get_task_count(self, obj):
        return obj.tasks.count()

    class Meta:
        model = Job
        fields = (
            "id", "name", "algorithm", "parameters", "execution", "status",
            "progress", "created_at", "started_at", "completed_at",
            "failure_reason", "revision", "result", "task_count",
        )
        read_only_fields = fields
