// Maps Django's authoritative records onto the telemetry store's
// seed model. Shared by the NATS consumer (startup seeding) and the
// SignalR hub (on-demand seeding for a job the store has not seen).

using System.Text.Json;
using ComputeForge.Core;

namespace ComputeForge.Infrastructure;

public static class DjangoSeedMapper
{
    public static DjangoJobSeed Map(
        DjangoJobDto job,
        IReadOnlyList<DjangoTaskDto> tasks,
        IReadOnlyList<DjangoEventDto> events,
        DjangoResultDto? result)
    {
        long totalSamples = 0;
        if (job.Parameters.ValueKind == JsonValueKind.Object
            && job.Parameters.TryGetProperty("samples", out var samplesEl)
            && samplesEl.ValueKind == JsonValueKind.Number
            && samplesEl.TryGetInt64(out var samples))
        {
            totalSamples = samples;
        }

        int? maxRetries = null;
        if (job.Execution.ValueKind == JsonValueKind.Object
            && job.Execution.TryGetProperty("maxRetries", out var retriesEl)
            && retriesEl.ValueKind == JsonValueKind.Number
            && retriesEl.TryGetInt32(out var retries))
        {
            maxRetries = retries;
        }

        var taskSeeds = tasks.Select(t => new DjangoTaskSeed(
            t.Id, t.PartitionIndex, t.Samples, MapTaskStatus(t.Status), t.Attempt,
            t.StartedAt, t.CompletedAt, t.ErrorMessage, t.K8sJobName, t.PodName)).ToList();

        var eventList = new List<LifecycleEvent>();
        foreach (var e in events)
        {
            if (!LifecycleEvent.KnownTypes.Contains(e.EventType))
            {
                continue;
            }

            var payload = e.Payload.ValueKind == JsonValueKind.Object
                ? e.Payload.Clone()
                : JsonDocument.Parse("{}").RootElement.Clone();
            int? attempt = null;
            if (payload.ValueKind == JsonValueKind.Object
                && payload.TryGetProperty("attempt", out var attemptEl)
                && attemptEl.ValueKind == JsonValueKind.Number
                && attemptEl.TryGetInt32(out var attemptValue))
            {
                attempt = attemptValue;
            }

            eventList.Add(new LifecycleEvent(
                1, e.EventId, e.EventType, job.Id, e.TaskId, attempt, e.Sequence,
                e.CreatedAt, e.Source, payload));
        }

        JobResultData? resultData = null;
        if (result is not null)
        {
            var taskResults = new List<JsonElement>();
            if (result.TaskResults.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in result.TaskResults.EnumerateArray())
                {
                    taskResults.Add(item.Clone());
                }
            }

            resultData = new JobResultData(
                result.EstimatedPi, result.AbsoluteError, result.TotalSamples,
                result.TotalHits, result.Workers, result.ThreadsPerWorker,
                result.ComputeDurationMs, result.EndToEndDurationMs, taskResults);
        }

        return new DjangoJobSeed(
            job.Id, job.Status, job.Name, job.Algorithm, totalSamples, maxRetries,
            job.StartedAt, job.CompletedAt, job.FailureReason, taskSeeds, eventList, resultData);
    }

    private static string MapTaskStatus(string status) => status switch
    {
        "PENDING" or "SUBMITTED" or "RUNNING" or "SUCCEEDED" or "FAILED"
            or "RETRYING" or "CANCELLED" => status,
        _ => "PENDING",
    };
}
