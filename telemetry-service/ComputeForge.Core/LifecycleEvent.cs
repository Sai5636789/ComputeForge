// Versioned lifecycle event contract shared by Django, Rust, C# and
// TypeScript (shared-contracts/events/lifecycle-event.schema.json).
// Every service validates at its boundary; invalid events are logged
// and acknowledged, never allowed to poison the consumer.

using System.Text.Json;

namespace ComputeForge.Core;

public sealed record LifecycleEvent(
    int SchemaVersion,
    Guid EventId,
    string EventType,
    Guid JobId,
    Guid? TaskId,
    int? Attempt,
    long? Sequence,
    DateTimeOffset Timestamp,
    string Source,
    JsonElement Payload)
{
    public static readonly string[] KnownTypes =
    [
        "JOB_SUBMITTED", "JOB_QUEUED", "JOB_SCHEDULING", "JOB_STARTED",
        "TASK_CREATED", "TASK_STARTED", "TASK_PROGRESS", "TASK_COMPLETED",
        "TASK_FAILED", "TASK_RETRYING", "JOB_AGGREGATING", "JOB_COMPLETED",
        "JOB_FAILED", "JOB_CANCEL_REQUESTED", "JOB_CANCELLED", "JOB_TIMED_OUT",
        "ALERT_CREATED",
    ];

    public static readonly string[] KnownSources =
        ["django", "orchestrator", "worker", "telemetry", "frontend"];

    public static readonly string[] TerminalJobStatuses =
        ["COMPLETED", "FAILED", "CANCELLED", "TIMED_OUT"];

    public static bool TryParse(JsonElement json, out LifecycleEvent? evt, out string? error)
    {
        evt = null;
        error = null;
        if (json.ValueKind != JsonValueKind.Object)
        {
            error = "event is not a JSON object";
            return false;
        }

        if (!json.TryGetProperty("schemaVersion", out var schemaVersion)
            || schemaVersion.ValueKind != JsonValueKind.Number
            || !schemaVersion.TryGetInt32(out var version)
            || version != 1)
        {
            error = "schemaVersion must be 1";
            return false;
        }

        if (!TryGetGuid(json, "eventId", out var eventId))
        {
            error = "eventId must be a UUID";
            return false;
        }

        if (!json.TryGetProperty("eventType", out var eventTypeEl)
            || eventTypeEl.ValueKind != JsonValueKind.String
            || !KnownTypes.Contains(eventTypeEl.GetString()))
        {
            error = "eventType is missing or unknown";
            return false;
        }

        if (!TryGetGuid(json, "jobId", out var jobId))
        {
            error = "jobId must be a UUID";
            return false;
        }

        Guid? taskId = null;
        if (json.TryGetProperty("taskId", out var taskIdEl)
            && taskIdEl.ValueKind == JsonValueKind.String)
        {
            if (!Guid.TryParse(taskIdEl.GetString(), out var parsed))
            {
                error = "taskId must be a UUID when present";
                return false;
            }

            taskId = parsed;
        }

        int? attempt = null;
        if (json.TryGetProperty("attempt", out var attemptEl)
            && attemptEl.ValueKind == JsonValueKind.Number
            && attemptEl.TryGetInt32(out var attemptValue))
        {
            if (attemptValue < 1)
            {
                error = "attempt must be >= 1";
                return false;
            }

            attempt = attemptValue;
        }

        long? sequence = null;
        if (json.TryGetProperty("sequence", out var sequenceEl)
            && sequenceEl.ValueKind == JsonValueKind.Number
            && sequenceEl.TryGetInt64(out var sequenceValue))
        {
            if (sequenceValue < 0)
            {
                error = "sequence must be >= 0";
                return false;
            }

            sequence = sequenceValue;
        }

        if (!json.TryGetProperty("timestamp", out var timestampEl)
            || timestampEl.ValueKind != JsonValueKind.String
            || !DateTimeOffset.TryParse(timestampEl.GetString(), out var timestamp))
        {
            error = "timestamp must be an ISO-8601 date-time";
            return false;
        }

        if (!json.TryGetProperty("source", out var sourceEl)
            || sourceEl.ValueKind != JsonValueKind.String
            || !KnownSources.Contains(sourceEl.GetString()))
        {
            error = "source is missing or unknown";
            return false;
        }

        var payload = json.TryGetProperty("payload", out var payloadEl)
            && payloadEl.ValueKind == JsonValueKind.Object
            ? payloadEl.Clone()
            : JsonDocument.Parse("{}").RootElement.Clone();

        evt = new LifecycleEvent(
            version,
            eventId,
            eventTypeEl.GetString()!,
            jobId,
            taskId,
            attempt,
            sequence,
            timestamp,
            sourceEl.GetString()!,
            payload);
        return true;
    }

    private static bool TryGetGuid(JsonElement json, string property, out Guid value)
    {
        value = Guid.Empty;
        return json.TryGetProperty(property, out var el)
            && el.ValueKind == JsonValueKind.String
            && Guid.TryParse(el.GetString(), out value);
    }
}
