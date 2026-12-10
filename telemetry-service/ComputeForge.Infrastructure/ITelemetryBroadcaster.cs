// Contract the telemetry service uses to push live updates to SignalR
// clients. Implemented in the Api project (which owns the hub); the
// Infrastructure consumer only depends on this interface.

using ComputeForge.Core;

namespace ComputeForge.Infrastructure;

public interface ITelemetryBroadcaster
{
    Task BroadcastAsync(
        Guid jobId, string method, object payload, CancellationToken cancellationToken);
}
