// In-memory telemetry store: bounded per-job projections built from
// real NATS events, plus alerts. This is NOT durable storage — Django's
// authoritative records are the recovery source (see Django seeding),
// and the store is rebuilt from them after a restart.

using System.Collections.Concurrent;

namespace ComputeForge.Core;

/// <summary>Snapshot of one job as seeded from Django's authoritative records.</summary>
public sealed record DjangoJobSeed(
    Guid JobId,
    string Status,
    string? Name,
    string? Algorithm,
    long TotalSamples,
    int? MaxRetries,
    DateTimeOffset? StartedAt,
    DateTimeOffset? CompletedAt,
    string? FailureReason,
    IReadOnlyList<DjangoTaskSeed> Tasks,
    IReadOnlyList<LifecycleEvent> Events,
    JobResultData? Result);

public sealed record DjangoTaskSeed(
    Guid TaskId,
    int PartitionIndex,
    long Samples,
    string Status,
    int Attempt,
    DateTimeOffset? StartedAt,
    DateTimeOffset? CompletedAt,
    string? ErrorMessage,
    string? K8sJobName,
    string? PodName);

/// <summary>
/// Thread-safe store of live job projections and alerts. All mutation
/// goes through one lock; reads take cheap snapshots.
/// </summary>
public sealed class TelemetryStore
{
    private const int MaxSeenEventIds = 20_000;
    private const int MaxAlerts = 500;

    private readonly object _gate = new();
    private readonly ConcurrentDictionary<Guid, JobProjection> _jobs = new();
    private readonly HashSet<Guid> _seenEventIds = [];
    private readonly Queue<Guid> _seenEventOrder = new();
    private readonly List<Alert> _alerts = [];
    private readonly HashSet<(Guid JobId, string Type)> _activeSweepAlerts = [];

    /// <summary>
    /// Apply one validated event. Returns the projection and any alerts
    /// the event generated. Replays (same eventId) are ignored.
    /// </summary>
    public (JobProjection Projection, IReadOnlyList<Alert> Alerts) ApplyEvent(LifecycleEvent evt)
    {
        lock (_gate)
        {
            if (!MarkSeen(evt.EventId))
            {
                // Duplicate delivery: return the current projection, no alerts.
                var existing = GetOrCreateJobLocked(evt.JobId);
                return (existing, []);
            }

            var projection = GetOrCreateJobLocked(evt.JobId);
            var hadLiveEvents = projection.Timeline.Count > 0;
            projection.Apply(evt);
            var alerts = AlertEngine.FromEvent(projection, evt);
            AddAlertsLocked(alerts);

            // A state change closes any active sweep alert episode for the job.
            if (hadLiveEvents || projection.Status != "UNKNOWN")
            {
                ClearSweepAlertsLocked(evt.JobId);
            }

            return (projection, alerts);
        }
    }

    /// <summary>
    /// Seed a projection from Django's authoritative records. Safe to call
    /// repeatedly: live event state is never overwritten by older seed
    /// data, and seeded events are deduplicated by eventId.
    /// </summary>
    public JobProjection SeedFromDjango(DjangoJobSeed seed)
    {
        lock (_gate)
        {
            var projection = GetOrCreateJobLocked(seed.JobId);
            var hasLiveEvents = projection.Timeline.Count > 0;
            var isFresh = projection.Status == "UNKNOWN";

            projection.Name ??= seed.Name;
            projection.Algorithm ??= seed.Algorithm;
            projection.MaxRetries ??= seed.MaxRetries;
            if (projection.TotalSamples == 0 && seed.TotalSamples > 0)
            {
                projection.TotalSamples = seed.TotalSamples;
            }

            if (isFresh)
            {
                projection.Status = seed.Status;
                projection.StartedAt = seed.StartedAt;
                projection.CompletedAt = seed.CompletedAt;
                projection.FailureReason = seed.FailureReason;
                projection.Result ??= seed.Result;
            }

            foreach (var taskSeed in seed.Tasks)
            {
                if (!projection.Tasks.TryGetValue(taskSeed.TaskId, out var task))
                {
                    task = new TaskProjection { TaskId = taskSeed.TaskId };
                    projection.Tasks[taskSeed.TaskId] = task;
                }

                // Seed fills in task details only when the task has no live
                // state yet (a live TASK_* event always wins).
                if (task.Status is "PENDING" or "UNKNOWN")
                {
                    task.PartitionIndex = taskSeed.PartitionIndex;
                    task.Samples = taskSeed.Samples;
                    task.Status = taskSeed.Status;
                    task.Attempt = taskSeed.Attempt;
                    task.StartedAt = taskSeed.StartedAt;
                    task.CompletedAt = taskSeed.CompletedAt;
                    task.ErrorMessage = taskSeed.ErrorMessage;
                    task.K8sJobName = taskSeed.K8sJobName;
                    task.PodName = taskSeed.PodName;
                    if (task.Status == "SUCCEEDED")
                    {
                        task.CompletedSamples = task.Samples;
                    }
                }
            }

            if (!hasLiveEvents)
            {
                projection.CompletedSamples = projection.Tasks.Values.Sum(t => t.CompletedSamples);
            }

            foreach (var evt in seed.Events)
            {
                if (MarkSeen(evt.EventId))
                {
                    projection.Timeline.Add(evt);
                }
            }

            // Regenerate alerts from the seeded history: alerts are
            // in-memory and do not survive a restart, but the job's
            // real failure/timeout events are still in Django. Dedup
            // by source event id (see AddAlertsLocked) keeps a second
            // seed of the same job from duplicating them.
            foreach (var evt in seed.Events)
            {
                AddAlertsLocked(AlertEngine.FromEvent(projection, evt));
            }

            projection.Timeline.Sort((a, b) => a.Timestamp.CompareTo(b.Timestamp));
            while (projection.Timeline.Count > 200)
            {
                projection.Timeline.RemoveAt(0);
            }

            projection.SeededFromDjango = true;
            projection.UpdatedAt = DateTimeOffset.UtcNow;
            return projection;
        }
    }

    public JobProjection? GetJob(Guid jobId)
    {
        _jobs.TryGetValue(jobId, out var projection);
        return projection;
    }

    public IReadOnlyList<JobProjection> GetAllJobs()
    {
        lock (_gate)
        {
            return _jobs.Values.OrderByDescending(j => j.UpdatedAt).Take(200).ToList();
        }
    }

    public int TrackedJobCount => _jobs.Count;

    public IReadOnlyList<Alert> GetAlerts(Guid? jobId = null)
    {
        lock (_gate)
        {
            var query = _alerts.AsEnumerable();
            if (jobId is not null)
            {
                query = query.Where(a => a.JobId == jobId.Value);
            }

            return query.OrderByDescending(a => a.CreatedAt).Take(200).ToList();
        }
    }

    /// <summary>
    /// Periodic sweep for staleness alerts: jobs stuck in QUEUED/SCHEDULING
    /// with no update, and jobs stuck in AGGREGATING with no result.
    /// One alert per (job, type) episode; a state change re-arms it.
    /// </summary>
    public IReadOnlyList<Alert> SweepStaleJobs(DateTimeOffset now, TimeSpan prolongedPendingAfter)
    {
        lock (_gate)
        {
            var generated = new List<Alert>();
            foreach (var job in _jobs.Values)
            {
                if (job.IsTerminal)
                {
                    ClearSweepAlertsLocked(job.JobId);
                    continue;
                }

                var idleFor = now - job.UpdatedAt;
                if (idleFor < prolongedPendingAfter)
                {
                    continue;
                }

                string? type = job.Status switch
                {
                    "QUEUED" or "SCHEDULING" => "ProlongedPending",
                    "AGGREGATING" => "MissingResult",
                    _ => null,
                };
                if (type is null)
                {
                    continue;
                }

                var key = (job.JobId, type);
                if (_activeSweepAlerts.Contains(key))
                {
                    continue;
                }

                var message = type == "ProlongedPending"
                    ? $"Job has been {job.Status} for {idleFor.TotalSeconds:F0}s with no progress."
                    : $"Job has been AGGREGATING for {idleFor.TotalSeconds:F0}s with no result.";
                var alert = new Alert(
                    Guid.NewGuid(), job.JobId, null, type, "warning", message, now, null);
                generated.Add(alert);
                _activeSweepAlerts.Add(key);
            }

            AddAlertsLocked(generated);
            return generated;
        }
    }

    private bool MarkSeen(Guid eventId)
    {
        if (!_seenEventIds.Add(eventId))
        {
            return false;
        }

        _seenEventOrder.Enqueue(eventId);
        while (_seenEventOrder.Count > MaxSeenEventIds && _seenEventOrder.TryDequeue(out var oldest))
        {
            _seenEventIds.Remove(oldest);
        }

        return true;
    }

    private void AddAlertsLocked(IReadOnlyList<Alert> alerts)
    {
        foreach (var alert in alerts)
        {
            // One alert per source event: a job seeded twice (e.g.
            // consumer seed, then a hub on-demand seed) must not
            // duplicate the alert for the same JOB_FAILED event.
            if (alert.SourceEventId is not null
                && _alerts.Any(a => a.SourceEventId == alert.SourceEventId))
            {
                continue;
            }

            _alerts.Add(alert);
        }

        while (_alerts.Count > MaxAlerts)
        {
            _alerts.RemoveAt(0);
        }
    }

    private void ClearSweepAlertsLocked(Guid jobId)
    {
        _activeSweepAlerts.RemoveWhere(k => k.JobId == jobId);
    }

    private JobProjection GetOrCreateJobLocked(Guid jobId)
    {
        if (!_jobs.TryGetValue(jobId, out var projection))
        {
            projection = new JobProjection { JobId = jobId };
            _jobs[jobId] = projection;
        }

        return projection;
    }
}
