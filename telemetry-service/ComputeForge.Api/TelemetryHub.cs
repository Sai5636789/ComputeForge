// Telemetry SignalR hub: authorized, job-scoped live updates.
//
// Clients authenticate with their Django-issued JWT in the
// Authorization: Bearer header (the repo rule: tokens never travel
// in query parameters or URLs). That is why the browser client
// connects with the LongPolling transport, not WebSockets —
// a browser WebSocket handshake cannot carry an Authorization
// header, and the SignalR SSE transport is EventSource-based, which
// also cannot send headers. Subscribing to a job verifies ownership
// an unknown job or another user's job is rejected with a
// HubException, never with the other user's events.
//
// Server events (all carry jobId): JobStatusChanged, TaskStatusChanged,
// TaskProgressUpdated, JobCompleted, JobFailed, JobCancelled, AlertCreated.
// Reconnection: the client re-subscribes on reconnect and can always
// recover full state from the telemetry REST endpoints.

using ComputeForge.Core;
using ComputeForge.Infrastructure;
using Microsoft.AspNetCore.Authorization;
using Microsoft.AspNetCore.SignalR;

namespace ComputeForge.Api;

[Authorize]
public sealed class TelemetryHub : Hub
{
    private readonly TelemetryStore _store;
    private readonly DjangoClient _django;
    private readonly ILogger<TelemetryHub> _logger;

    public TelemetryHub(TelemetryStore store, DjangoClient django, ILogger<TelemetryHub> logger)
    {
        _store = store;
        _django = django;
        _logger = logger;
    }

    public static string GroupName(Guid jobId) => $"job:{jobId}";

    public async Task SubscribeToJob(string jobId)
    {
        if (!Guid.TryParse(jobId, out var id))
        {
            throw new HubException("Invalid job id.");
        }

        var token = GetAccessToken();
        if (token is null)
        {
            throw new HubException("Not authenticated.");
        }

        // Django is authoritative for ownership: 404 means unknown or
        // another user's job, and both are rejected the same way.
        var job = await _django.GetJobAsync(id, token, Context.ConnectionAborted);
        if (job is null)
        {
            _logger.LogWarning(
                "Rejected subscription to job {JobId} from connection {ConnectionId}: not accessible",
                id, Context.ConnectionId);
            throw new HubException("Job not found or not accessible.");
        }

        await EnsureProjectionAsync(id, token);
        await Groups.AddToGroupAsync(Context.ConnectionId, GroupName(id), Context.ConnectionAborted);
        _logger.LogInformation(
            "Connection {ConnectionId} subscribed to job {JobId}", Context.ConnectionId, id);

        // Immediate snapshot so the client never waits for the next event.
        var projection = _store.GetJob(id);
        if (projection is not null)
        {
            await Clients.Caller.SendAsync(
                "JobStatusChanged", TelemetryDtos.FromProjection(projection),
                Context.ConnectionAborted);
        }
    }

    public async Task UnsubscribeFromJob(string jobId)
    {
        if (Guid.TryParse(jobId, out var id))
        {
            await Groups.RemoveFromGroupAsync(Context.ConnectionId, GroupName(id), Context.ConnectionAborted);
        }
    }

    private string? GetAccessToken()
    {
        // Header only — tokens never travel in query parameters or URLs.
        var http = Context.GetHttpContext();
        var header = http?.Request.Headers.Authorization.FirstOrDefault();
        return header is not null && header.StartsWith("Bearer ", StringComparison.OrdinalIgnoreCase)
            ? header["Bearer ".Length..]
            : null;
    }

    private async Task EnsureProjectionAsync(Guid jobId, string token)
    {
        var existing = _store.GetJob(jobId);
        if (existing is not null && existing.TotalTasks > 0 && existing.TotalSamples > 0)
        {
            return;
        }

        // Seed (or enrich) from Django: the live event stream never
        // carries JOB_SUBMITTED/JOB_QUEUED (Django records them
        // locally) and a job that fails at scheduling never gets
        // TASK_CREATED events, so a live-only projection would show
        // 0 tasks and 0 samples. Seeding never overwrites live state.
        var job = await _django.GetJobAsync(jobId, token, Context.ConnectionAborted);
        if (job is null)
        {
            return;
        }

        var tasks = await _django.GetTasksAsync(jobId, token, Context.ConnectionAborted);
        var events = await _django.GetEventsAsync(jobId, token, Context.ConnectionAborted);
        var result = await _django.GetResultAsync(jobId, token, Context.ConnectionAborted);
        _store.SeedFromDjango(DjangoSeedMapper.Map(job, tasks, events, result));
    }
}
