// Pushes live updates to SignalR clients subscribed to a job's group.
// The NATS consumer and the alert sweep call this; they never touch
// SignalR types directly.

using ComputeForge.Infrastructure;
using Microsoft.AspNetCore.SignalR;

namespace ComputeForge.Api;

public sealed class TelemetryBroadcaster : ITelemetryBroadcaster
{
    private readonly IHubContext<TelemetryHub> _hub;

    public TelemetryBroadcaster(IHubContext<TelemetryHub> hub)
    {
        _hub = hub;
    }

    public Task BroadcastAsync(
        Guid jobId, string method, object payload, CancellationToken cancellationToken) =>
        _hub.Clients.Group(TelemetryHub.GroupName(jobId))
            .SendAsync(method, payload, cancellationToken);
}
