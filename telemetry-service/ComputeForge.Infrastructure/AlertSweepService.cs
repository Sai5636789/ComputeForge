// Periodic staleness sweep: jobs stuck in QUEUED/SCHEDULING with no
// update (prolonged pending) and jobs stuck in AGGREGATING with no
// result. Runs every 30s; thresholds are configuration, not guesses
// baked into the UI.

using ComputeForge.Core;
using Microsoft.Extensions.Configuration;
using Microsoft.Extensions.Hosting;
using Microsoft.Extensions.Logging;

namespace ComputeForge.Infrastructure;

public sealed class AlertSweepService : BackgroundService
{
    private readonly TelemetryStore _store;
    private readonly ITelemetryBroadcaster _broadcaster;
    private readonly TimeSpan _prolongedPendingAfter;
    private readonly ILogger<AlertSweepService> _logger;

    public AlertSweepService(
        TelemetryStore store,
        ITelemetryBroadcaster broadcaster,
        IConfiguration config,
        ILogger<AlertSweepService> logger)
    {
        _store = store;
        _broadcaster = broadcaster;
        var seconds = config.GetValue("Telemetry:ProlongedPendingSeconds", 120);
        _prolongedPendingAfter = TimeSpan.FromSeconds(Math.Max(30, seconds));
        _logger = logger;
    }

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        using var timer = new PeriodicTimer(TimeSpan.FromSeconds(30));
        while (await timer.WaitForNextTickAsync(stoppingToken))
        {
            try
            {
                var alerts = _store.SweepStaleJobs(DateTimeOffset.UtcNow, _prolongedPendingAfter);
                foreach (var alert in alerts)
                {
                    _logger.LogWarning(
                        "Staleness alert {Type} for job {JobId}: {Message}",
                        alert.Type, alert.JobId, alert.Message);
                    await _broadcaster.BroadcastAsync(
                        alert.JobId, "AlertCreated",
                        new
                        {
                            id = alert.Id,
                            jobId = alert.JobId,
                            taskId = alert.TaskId,
                            type = alert.Type,
                            severity = alert.Severity,
                            message = alert.Message,
                            createdAt = alert.CreatedAt,
                        },
                        stoppingToken);
                }
            }
            catch (OperationCanceledException) when (stoppingToken.IsCancellationRequested)
            {
                break;
            }
            catch (Exception ex)
            {
                _logger.LogError(ex, "Alert sweep failed");
            }
        }
    }
}
