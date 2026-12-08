// Core telemetry math: progress from real sample counts, never averaged
// percentages.

using ComputeForge.Core;
using Xunit;

namespace ComputeForge.Tests;

public sealed class JobTelemetryTests
{
    [Fact]
    public void ProgressUsesSampleCounts()
    {
        var telemetry = new JobTelemetry(
            JobId: Guid.NewGuid(),
            Status: "RUNNING",
            CompletedSamples: 2_500_000,
            TotalSamples: 10_000_000,
            CompletedTasks: 1,
            RunningTasks: 3,
            FailedTasks: 0,
            RetryCount: 0,
            StartedAt: DateTimeOffset.UtcNow.AddSeconds(-10),
            UpdatedAt: DateTimeOffset.UtcNow);

        Assert.Equal(0.25, telemetry.Progress);
    }

    [Fact]
    public void ProgressIsZeroWithoutSamples()
    {
        var telemetry = new JobTelemetry(
            JobId: Guid.NewGuid(),
            Status: "QUEUED",
            CompletedSamples: 0,
            TotalSamples: 0,
            CompletedTasks: 0,
            RunningTasks: 0,
            FailedTasks: 0,
            RetryCount: 0,
            StartedAt: null,
            UpdatedAt: null);

        Assert.Equal(0, telemetry.Progress);
        Assert.Null(telemetry.ThroughputSamplesPerSec(DateTimeOffset.UtcNow));
    }

    [Fact]
    public void ThroughputDividesByElapsedTime()
    {
        var start = DateTimeOffset.UtcNow.AddSeconds(-20);
        var telemetry = new JobTelemetry(
            JobId: Guid.NewGuid(),
            Status: "RUNNING",
            CompletedSamples: 1_000_000,
            TotalSamples: 10_000_000,
            CompletedTasks: 0,
            RunningTasks: 4,
            FailedTasks: 0,
            RetryCount: 0,
            StartedAt: start,
            UpdatedAt: DateTimeOffset.UtcNow);

        var throughput = telemetry.ThroughputSamplesPerSec(start.AddSeconds(20));
        Assert.NotNull(throughput);
        Assert.Equal(50_000, throughput.Value, precision: 0);
    }
}
