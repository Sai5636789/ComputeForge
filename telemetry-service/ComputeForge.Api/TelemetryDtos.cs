// API shapes for telemetry projections. Progress is always reported
// on a 0–100 scale, computed from real sample counts. Resource
// requests/limits are reported separately from measured usage — and
// measured usage is never invented: when the cluster cannot report
// it, the field is null with a reason, not zero.

using ComputeForge.Core;

namespace ComputeForge.Api;

public static class TelemetryDtos
{
    public static object FromProjection(JobProjection p)
    {
        var now = DateTimeOffset.UtcNow;
        return new
        {
            jobId = p.JobId,
            name = p.Name,
            algorithm = p.Algorithm,
            status = p.Status,
            progress = Math.Round(p.Progress * 100, 2),
            completedSamples = p.CompletedSamples,
            totalSamples = p.TotalSamples,
            completedTasks = p.CompletedTasks,
            runningTasks = p.RunningTasks,
            failedTasks = p.FailedTasks,
            totalTasks = p.TotalTasks,
            retryCount = p.RetryCount,
            failureCount = p.FailureCount,
            startedAt = p.StartedAt,
            completedAt = p.CompletedAt,
            updatedAt = p.UpdatedAt,
            elapsedMs = p.StartedAt is null
                ? (long?)null
                : (long)(now - p.StartedAt.Value).TotalMilliseconds,
            throughputSamplesPerSec = p.ThroughputSamplesPerSec(now) is { } t
                ? Math.Round(t, 1)
                : (double?)null,
            failureReason = p.FailureReason,
            seededFromDjango = p.SeededFromDjango,
            tasks = p.Tasks.Values
                .OrderBy(t => t.PartitionIndex)
                .Select(FromTask)
                .ToList(),
            result = p.Result is null ? null : FromResult(p.Result),
        };
    }

    public static object FromTask(TaskProjection t) => new
    {
        taskId = t.TaskId,
        partitionIndex = t.PartitionIndex,
        status = t.Status,
        samples = t.Samples,
        completedSamples = t.CompletedSamples,
        attempt = t.Attempt,
        startedAt = t.StartedAt,
        completedAt = t.CompletedAt,
        errorMessage = t.ErrorMessage,
        k8sJobName = t.K8sJobName,
        podName = t.PodName,
        computeDurationMs = t.ComputeDurationMs,
        estimatedPi = t.EstimatedPi,
        hits = t.Hits,
    };

    public static object FromResult(JobResultData r) => new
    {
        estimatedPi = r.EstimatedPi,
        absoluteError = r.AbsoluteError,
        totalSamples = r.TotalSamples,
        totalHits = r.TotalHits,
        workers = r.Workers,
        threadsPerWorker = r.ThreadsPerWorker,
        computeDurationMs = r.ComputeDurationMs,
        endToEndDurationMs = r.EndToEndDurationMs,
        taskResults = r.TaskResults,
    };

    public static object FromEvent(LifecycleEvent e) => new
    {
        eventId = e.EventId,
        eventType = e.EventType,
        jobId = e.JobId,
        taskId = e.TaskId,
        attempt = e.Attempt,
        sequence = e.Sequence,
        timestamp = e.Timestamp,
        source = e.Source,
        payload = e.Payload,
    };

    public static object FromAlert(Alert a) => new
    {
        id = a.Id,
        jobId = a.JobId,
        taskId = a.TaskId,
        type = a.Type,
        severity = a.Severity,
        message = a.Message,
        createdAt = a.CreatedAt,
        sourceEventId = a.SourceEventId,
    };

    public static object Summary(JobProjection p)
    {
        var now = DateTimeOffset.UtcNow;
        return new
        {
            jobId = p.JobId,
            status = p.Status,
            progress = Math.Round(p.Progress * 100, 2),
            completedSamples = p.CompletedSamples,
            totalSamples = p.TotalSamples,
            completedTasks = p.CompletedTasks,
            runningTasks = p.RunningTasks,
            failedTasks = p.FailedTasks,
            totalTasks = p.TotalTasks,
            retryCount = p.RetryCount,
            failureCount = p.FailureCount,
            startedAt = p.StartedAt,
            completedAt = p.CompletedAt,
            elapsedMs = p.StartedAt is null
                ? (long?)null
                : (long)((p.CompletedAt ?? now) - p.StartedAt.Value).TotalMilliseconds,
            throughputSamplesPerSec = p.ThroughputSamplesPerSec(p.CompletedAt ?? now) is { } t
                ? Math.Round(t, 1)
                : (double?)null,
            // Measured resource usage is only available from the cluster.
            // Telemetry never invents it; the frontend shows requests/limits
            // from the job record instead.
            measuredCpuMillicores = (long?)null,
            measuredMemoryMiB = (long?)null,
            measuredUsageNote = "No live cluster metrics available.",
            failureReason = p.FailureReason,
        };
    }
}
