// JobProjection aggregation rules: the job total is authoritative
// and is never shrunk by a partially created task set.

using System.Text.Json;
using ComputeForge.Core;
using Xunit;

namespace ComputeForge.Tests;

public sealed class JobProjectionTests
{
    private static LifecycleEvent Event(
        string type, Guid jobId, Guid? taskId, string payloadJson) =>
        new(1, Guid.NewGuid(), type, jobId, taskId, null, null,
            DateTimeOffset.UtcNow, "orchestrator",
            JsonDocument.Parse(payloadJson).RootElement.Clone());

    [Fact]
    public void ProgressKeepsJobTotalWhenOnlySomeTasksCreated()
    {
        var jobId = Guid.NewGuid();
        var taskId = Guid.NewGuid();
        var projection = new JobProjection { JobId = jobId };

        projection.Apply(Event("JOB_SUBMITTED", jobId, null,
            """{"name":"t","algorithm":"monte-carlo-pi","parameters":{"samples":1000000,"workers":4}}"""));
        projection.Apply(Event("TASK_CREATED", jobId, taskId,
            """{"partitionIndex":0,"samples":250000}"""));
        projection.Apply(Event("TASK_PROGRESS", jobId, taskId,
            """{"completedSamples":125000,"totalSamples":250000,"overallCompletedSamples":125000,"overallTotalSamples":1000000}"""));

        // 125000 of 1,000,000 requested samples — not 125000 of the
        // 250,000 samples of the one task created so far.
        Assert.Equal(0.125, projection.Progress);
        Assert.Equal(125000, projection.CompletedSamples);
        Assert.Equal(1000000, projection.TotalSamples);
    }

    [Fact]
    public void TerminalStateIsNotOverwrittenByStaleEvents()
    {
        var jobId = Guid.NewGuid();
        var projection = new JobProjection { JobId = jobId };

        projection.Apply(Event("JOB_COMPLETED", jobId, null,
            """{"estimatedPi":3.14159,"absoluteError":0.0001,"totalSamples":1000000,"totalHits":785398,"workers":4,"threadsPerWorker":1,"computeDurationMs":120,"endToEndDurationMs":1500,"taskResults":[]}"""));
        projection.Apply(Event("JOB_STARTED", jobId, null, "{}"));

        Assert.Equal("COMPLETED", projection.Status);
        Assert.NotNull(projection.Result);
    }
}
