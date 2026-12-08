// Telemetry domain model: bounded per-job projections computed from
// real NATS lifecycle events. Progress is always completed-samples over
// total-requested-samples — never an average of per-task percentages.

namespace ComputeForge.Core;

/// <summary>Live projection of one job's execution, built from events.</summary>
public sealed record JobTelemetry(
    Guid JobId,
    string Status,
    long CompletedSamples,
    long TotalSamples,
    int CompletedTasks,
    int RunningTasks,
    int FailedTasks,
    int RetryCount,
    DateTimeOffset? StartedAt,
    DateTimeOffset? UpdatedAt
)
{
    /// Overall progress as a fraction in [0, 1], from real sample counts.
    public double Progress =>
        TotalSamples <= 0 ? 0 : (double)CompletedSamples / TotalSamples;

    /// Throughput in samples/second, when both a start time and samples exist.
    public double? ThroughputSamplesPerSec(DateTimeOffset now) =>
        StartedAt is null || CompletedSamples <= 0
            ? null
            : CompletedSamples / Math.Max((now - StartedAt.Value).TotalSeconds, 0.001);
}
