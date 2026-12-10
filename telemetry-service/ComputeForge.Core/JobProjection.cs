// Live per-job telemetry projection, built only from real lifecycle
// events and Django's authoritative records. Progress is always
// completed-samples over total-requested-samples — never an average of
// per-task percentages. Mutated only under TelemetryStore's lock.

using System.Text.Json;

namespace ComputeForge.Core;

/// <summary>Aggregated result of a completed job (from JOB_COMPLETED).</summary>
public sealed record JobResultData(
    double EstimatedPi,
    double AbsoluteError,
    long TotalSamples,
    long TotalHits,
    int Workers,
    int ThreadsPerWorker,
    long ComputeDurationMs,
    long EndToEndDurationMs,
    IReadOnlyList<JsonElement> TaskResults);

/// <summary>Live state of one task within a job.</summary>
public sealed class TaskProjection
{
    public required Guid TaskId { get; set; }
    public int PartitionIndex { get; set; } = -1;
    public string Status { get; set; } = "PENDING";
    public long Samples { get; set; }
    public long CompletedSamples { get; set; }
    public int Attempt { get; set; } = 1;
    public DateTimeOffset? StartedAt { get; set; }
    public DateTimeOffset? CompletedAt { get; set; }
    public string? ErrorMessage { get; set; }
    public string? K8sJobName { get; set; }
    public string? PodName { get; set; }
    public long? ComputeDurationMs { get; set; }
    public double? EstimatedPi { get; set; }
    public long? Hits { get; set; }
}

/// <summary>
/// Live projection of one job. Terminal states are never overwritten by
/// stale events: once a job is terminal, later events are recorded in the
/// timeline but do not change status or task state.
/// </summary>
public sealed class JobProjection
{
    private const int MaxTimelineEvents = 200;

    public required Guid JobId { get; set; }
    public string Status { get; set; } = "UNKNOWN";
    public string? Name { get; set; }
    public string? Algorithm { get; set; }
    public long TotalSamples { get; set; }
    public long CompletedSamples { get; set; }
    public int RetryCount { get; set; }
    public int FailureCount { get; set; }
    public int? MaxRetries { get; set; }
    public DateTimeOffset? StartedAt { get; set; }
    public DateTimeOffset? CompletedAt { get; set; }
    public DateTimeOffset UpdatedAt { get; set; } = DateTimeOffset.UtcNow;
    public string? FailureReason { get; set; }
    public JobResultData? Result { get; set; }
    public bool SeededFromDjango { get; set; }
    public Dictionary<Guid, TaskProjection> Tasks { get; } = new();
    public List<LifecycleEvent> Timeline { get; } = [];

    /// Overall progress as a fraction in [0, 1], from real sample counts.
    public double Progress =>
        TotalSamples <= 0 ? 0 : (double)CompletedSamples / TotalSamples;

    public int CompletedTasks => Tasks.Values.Count(t => t.Status == "SUCCEEDED");
    public int RunningTasks => Tasks.Values.Count(t => t.Status == "RUNNING");
    public int FailedTasks => Tasks.Values.Count(t => t.Status == "FAILED");
    public int TotalTasks => Tasks.Count;

    public double? ThroughputSamplesPerSec(DateTimeOffset now) =>
        StartedAt is null || CompletedSamples <= 0
            ? null
            : CompletedSamples / Math.Max((now - StartedAt.Value).TotalSeconds, 0.001);

    public bool IsTerminal => LifecycleEvent.TerminalJobStatuses.Contains(Status);

    /// <summary>Apply one validated event. Returns true when job/task state changed.</summary>
    public bool Apply(LifecycleEvent evt)
    {
        AppendToTimeline(evt);
        UpdatedAt = DateTimeOffset.UtcNow;

        // Terminal states are never overwritten by stale events.
        if (IsTerminal)
        {
            return false;
        }

        var payload = evt.Payload;
        switch (evt.EventType)
        {
            case "JOB_SUBMITTED":
                Status = "QUEUED";
                Name ??= GetString(payload, "name");
                Algorithm ??= GetString(payload, "algorithm");
                if (TryGetNestedLong(payload, "parameters", "samples", out var submittedSamples))
                {
                    TotalSamples = submittedSamples;
                }

                break;
            case "JOB_QUEUED":
                Status = "QUEUED";
                break;
            case "JOB_SCHEDULING":
                Status = "SCHEDULING";
                break;
            case "JOB_STARTED":
                Status = "RUNNING";
                StartedAt ??= evt.Timestamp;
                break;
            case "JOB_AGGREGATING":
                Status = "AGGREGATING";
                break;
            case "JOB_COMPLETED":
                Status = "COMPLETED";
                CompletedAt = evt.Timestamp;
                Result = ParseResult(payload);
                break;
            case "JOB_FAILED":
                Status = "FAILED";
                FailureReason = GetString(payload, "reason");
                CompletedAt = evt.Timestamp;
                break;
            case "JOB_CANCEL_REQUESTED":
                Status = "CANCELLING";
                break;
            case "JOB_CANCELLED":
                Status = "CANCELLED";
                CompletedAt = evt.Timestamp;
                break;
            case "JOB_TIMED_OUT":
                Status = "TIMED_OUT";
                FailureReason = GetString(payload, "reason");
                CompletedAt = evt.Timestamp;
                break;
            case "TASK_CREATED":
            {
                var task = GetOrCreateTask(evt.TaskId);
                task.Status = "SUBMITTED";
                if (TryGetLong(payload, "samples", out var samples))
                {
                    task.Samples = samples;
                }

                if (TryGetInt(payload, "partitionIndex", out var partition))
                {
                    task.PartitionIndex = partition;
                }

                task.K8sJobName = GetString(payload, "k8sJobName") ?? task.K8sJobName;
                RecomputeTotals();
                break;
            }
            case "TASK_STARTED":
            {
                var task = GetOrCreateTask(evt.TaskId);
                task.Status = "RUNNING";
                task.StartedAt ??= evt.Timestamp;
                break;
            }
            case "TASK_PROGRESS":
            {
                var task = GetOrCreateTask(evt.TaskId);
                if (TryGetLong(payload, "completedSamples", out var completed))
                {
                    // Watermark: progress is monotonic per task.
                    task.CompletedSamples = Math.Max(task.CompletedSamples, completed);
                }

                if (TryGetLong(payload, "totalSamples", out var total) && task.Samples == 0)
                {
                    task.Samples = total;
                }

                if (TotalSamples == 0
                    && TryGetLong(payload, "overallTotalSamples", out var overallTotal))
                {
                    TotalSamples = overallTotal;
                }

                RecomputeTotals();
                break;
            }
            case "TASK_COMPLETED":
            {
                var task = GetOrCreateTask(evt.TaskId);
                task.Status = "SUCCEEDED";
                if (TryGetLong(payload, "samples", out var samples))
                {
                    task.Samples = samples;
                    task.CompletedSamples = Math.Max(task.CompletedSamples, samples);
                }

                if (TryGetLong(payload, "computeDurationMs", out var duration))
                {
                    task.ComputeDurationMs = duration;
                }

                if (TryGetDouble(payload, "estimatedPi", out var pi))
                {
                    task.EstimatedPi = pi;
                }

                if (TryGetLong(payload, "hits", out var hits))
                {
                    task.Hits = hits;
                }

                task.CompletedAt = evt.Timestamp;
                RecomputeTotals();
                break;
            }
            case "TASK_FAILED":
            {
                var task = GetOrCreateTask(evt.TaskId);
                task.Status = "FAILED";
                task.ErrorMessage = GetString(payload, "reason");
                task.CompletedAt = evt.Timestamp;
                FailureCount++;
                break;
            }
            case "TASK_RETRYING":
            {
                var task = GetOrCreateTask(evt.TaskId);
                task.Status = "RETRYING";
                task.Attempt = evt.Attempt ?? task.Attempt + 1;
                RetryCount++;
                break;
            }
            case "ALERT_CREATED":
                // Alerts are handled by the alert engine; no state change.
                break;
        }

        return true;
    }

    private TaskProjection GetOrCreateTask(Guid? taskId)
    {
        var id = taskId ?? Guid.Empty;
        if (!Tasks.TryGetValue(id, out var task))
        {
            task = new TaskProjection { TaskId = id };
            Tasks[id] = task;
        }

        return task;
    }

    private void RecomputeTotals()
    {
        CompletedSamples = Tasks.Values.Sum(t => t.CompletedSamples);
        // The job total comes from JOB_SUBMITTED (parameters.samples),
        // TASK_PROGRESS (overallTotalSamples), or the Django seed — it
        // is authoritative. Only fall back to the sum of known task
        // samples while the job total is still unknown; otherwise a
        // partially created task set would shrink the denominator and
        // inflate progress (e.g. 1 of 4 tasks created: 125000/250000
        // instead of 125000/1000000).
        if (TotalSamples == 0)
        {
            var taskTotal = Tasks.Values.Sum(t => t.Samples);
            if (taskTotal > 0)
            {
                TotalSamples = taskTotal;
            }
        }
    }

    private void AppendToTimeline(LifecycleEvent evt)
    {
        Timeline.Add(evt);
        if (Timeline.Count > MaxTimelineEvents)
        {
            Timeline.RemoveRange(0, Timeline.Count - MaxTimelineEvents);
        }
    }

    private static JobResultData? ParseResult(JsonElement payload)
    {
        if (!TryGetDouble(payload, "estimatedPi", out var pi)
            || !TryGetLong(payload, "totalSamples", out var totalSamples))
        {
            return null;
        }

        TryGetDouble(payload, "absoluteError", out var absError);
        TryGetLong(payload, "totalHits", out var totalHits);
        TryGetInt(payload, "workers", out var workers);
        TryGetInt(payload, "threadsPerWorker", out var threads);
        TryGetLong(payload, "computeDurationMs", out var computeMs);
        TryGetLong(payload, "endToEndDurationMs", out var endToEndMs);
        var taskResults = new List<JsonElement>();
        if (payload.TryGetProperty("taskResults", out var tasksEl)
            && tasksEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in tasksEl.EnumerateArray())
            {
                taskResults.Add(item.Clone());
            }
        }

        return new JobResultData(
            pi, absError, totalSamples, totalHits, workers, threads,
            computeMs, endToEndMs, taskResults);
    }

    internal static string? GetString(JsonElement payload, string property) =>
        payload.ValueKind == JsonValueKind.Object
        && payload.TryGetProperty(property, out var el)
        && el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : null;

    internal static bool TryGetLong(JsonElement payload, string property, out long value)
    {
        value = 0;
        return payload.ValueKind == JsonValueKind.Object
            && payload.TryGetProperty(property, out var el)
            && el.ValueKind == JsonValueKind.Number
            && el.TryGetInt64(out value);
    }

    internal static bool TryGetInt(JsonElement payload, string property, out int value)
    {
        value = 0;
        return payload.ValueKind == JsonValueKind.Object
            && payload.TryGetProperty(property, out var el)
            && el.ValueKind == JsonValueKind.Number
            && el.TryGetInt32(out value);
    }

    internal static bool TryGetDouble(JsonElement payload, string property, out double value)
    {
        value = 0;
        return payload.ValueKind == JsonValueKind.Object
            && payload.TryGetProperty(property, out var el)
            && el.ValueKind == JsonValueKind.Number
            && el.TryGetDouble(out value);
    }

    internal static bool TryGetNestedLong(
        JsonElement payload, string parent, string property, out long value)
    {
        value = 0;
        return payload.ValueKind == JsonValueKind.Object
            && payload.TryGetProperty(parent, out var parentEl)
            && TryGetLong(parentEl, property, out value);
    }
}
