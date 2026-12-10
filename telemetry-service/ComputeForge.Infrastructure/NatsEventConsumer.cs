// Independent durable NATS consumer for workload events.
//
// The consumer is created BEFORE Django seeding starts, so no event
// published after that point can be missed: JetStream holds undelivered
// messages until the consume loop starts. Seeding then rebuilds
// projections from Django's authoritative records; the live loop only
// ever sees new events (DeliverPolicy.New), and eventId deduplication
// makes any overlap harmless.
//
// Reconnection: NATS.Net reconnects automatically; a broken consume
// enumerator is recreated with backoff. Invalid messages are logged
// and acknowledged (poison handling) — they never stall the loop.
// Handler failures are left unacknowledged so JetStream redelivers
// them (bounded by MaxDeliver).

using System.Text.Json;
using Microsoft.Extensions.Configuration;
using Microsoft.Extensions.Hosting;
using Microsoft.Extensions.Logging;
using NATS.Client.Core;
using NATS.Client.JetStream;
using NATS.Client.JetStream.Models;
using NATS.Client.Serializers.Json;
using NATS.Net;
using ComputeForge.Core;

namespace ComputeForge.Infrastructure;

public sealed class NatsEventConsumer : BackgroundService
{
    private static readonly string[] Subjects =
    [
        "computeforge.events.jobs.lifecycle",
        "computeforge.events.tasks.lifecycle",
        "computeforge.events.tasks.progress",
        "computeforge.events.alerts",
    ];

    private readonly TelemetryStore _store;
    private readonly DjangoClient _django;
    private readonly ITelemetryBroadcaster _broadcaster;
    private readonly IConfiguration _config;
    private readonly ILogger<NatsEventConsumer> _logger;

    private volatile bool _connected;

    public bool IsConnected => _connected;

    public NatsEventConsumer(
        TelemetryStore store,
        DjangoClient django,
        ITelemetryBroadcaster broadcaster,
        IConfiguration config,
        ILogger<NatsEventConsumer> logger)
    {
        _store = store;
        _django = django;
        _broadcaster = broadcaster;
        _config = config;
        _logger = logger;
    }

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        var natsUrl = _config["Nats:Url"] ?? "nats://localhost:4222";

        while (!stoppingToken.IsCancellationRequested)
        {
            try
            {
                await RunOnceAsync(natsUrl, stoppingToken);
            }
            catch (OperationCanceledException) when (stoppingToken.IsCancellationRequested)
            {
                break;
            }
            catch (Exception ex)
            {
                _connected = false;
                _logger.LogError(ex, "Telemetry NATS consumer failed; retrying in 5s");
                try
                {
                    await Task.Delay(TimeSpan.FromSeconds(5), stoppingToken);
                }
                catch (OperationCanceledException)
                {
                    break;
                }
            }
        }
    }

    private async Task RunOnceAsync(string natsUrl, CancellationToken stoppingToken)
    {
        var streamName = _config["Nats:Stream"] ?? "COMPUTE_EVENTS";
        var consumerName = _config["Nats:Consumer"] ?? "telemetry-events";

        await using var connection = new NatsConnection(
            new NatsOpts { Url = natsUrl, Name = "computeforge-telemetry" });
        await connection.ConnectAsync();
        _connected = true;
        _logger.LogInformation("Telemetry connected to NATS at {Url}", natsUrl);

        var js = connection.CreateJetStreamContext();
        var consumer = await js.CreateOrUpdateConsumerAsync(
            streamName,
            new ConsumerConfig(consumerName)
            {
                DurableName = consumerName,
                DeliverPolicy = ConsumerConfigDeliverPolicy.New,
                AckPolicy = ConsumerConfigAckPolicy.Explicit,
                FilterSubjects = Subjects,
                MaxDeliver = 5,
                AckWait = TimeSpan.FromSeconds(30),
                MaxAckPending = 100,
            },
            stoppingToken);
        _logger.LogInformation(
            "Telemetry durable consumer {Consumer} ready on stream {Stream}", consumerName, streamName);

        // Seed from Django BEFORE consuming: the consumer already exists,
        // so nothing published from here on is lost.
        await SeedFromDjangoAsync(stoppingToken);

        var serializer = new NatsJsonSerializer<JsonElement>();
        await foreach (var msg in consumer.ConsumeAsync(
                           serializer,
                           new NatsJSConsumeOpts { MaxMsgs = 100 },
                           stoppingToken))
        {
            if (msg.Error is not null)
            {
                _logger.LogError("JetStream consumer error: {Error}", msg.Error);
                throw new InvalidOperationException($"JetStream consumer error: {msg.Error}");
            }

            await HandleMessageAsync(msg, stoppingToken);
        }
    }

    private async Task HandleMessageAsync(
        INatsJSMsg<JsonElement> msg, CancellationToken stoppingToken)
    {
        if (!LifecycleEvent.TryParse(msg.Data, out var evt, out var error) || evt is null)
        {
            // Poison message: log and acknowledge so it never blocks the stream.
            _logger.LogWarning("Dropping invalid lifecycle event: {Error}", error);
            await msg.AckAsync(cancellationToken: stoppingToken);
            return;
        }

        try
        {
            var (projection, alerts) = _store.ApplyEvent(evt);
            await BroadcastEventAsync(evt, projection, stoppingToken);
            foreach (var alert in alerts)
            {
                await _broadcaster.BroadcastAsync(
                    evt.JobId, "AlertCreated", AlertPayload(alert), stoppingToken);
            }

            await msg.AckAsync(cancellationToken: stoppingToken);
        }
        catch (Exception ex)
        {
            // No ack: JetStream redelivers after AckWait (bounded by MaxDeliver).
            _logger.LogError(ex, "Failed to apply event {EventId}; leaving unacknowledged", evt.EventId);
        }
    }

    private async Task BroadcastEventAsync(
        LifecycleEvent evt, JobProjection projection, CancellationToken stoppingToken)
    {
        var method = evt.EventType switch
        {
            "TASK_PROGRESS" => "TaskProgressUpdated",
            "TASK_STARTED" or "TASK_CREATED" or "TASK_RETRYING" => "TaskStatusChanged",
            "TASK_COMPLETED" or "TASK_FAILED" => "TaskStatusChanged",
            "JOB_COMPLETED" => "JobCompleted",
            "JOB_FAILED" or "JOB_TIMED_OUT" => "JobFailed",
            "JOB_CANCELLED" => "JobCancelled",
            "ALERT_CREATED" => "AlertCreated",
            _ => "JobStatusChanged",
        };
        await _broadcaster.BroadcastAsync(
            evt.JobId, method, TelemetryPayload(projection, evt), stoppingToken);
    }

    private static object TelemetryPayload(JobProjection projection, LifecycleEvent evt) =>
        new
        {
            jobId = projection.JobId,
            status = projection.Status,
            progress = Math.Round(projection.Progress * 100, 2),
            completedSamples = projection.CompletedSamples,
            totalSamples = projection.TotalSamples,
            completedTasks = projection.CompletedTasks,
            runningTasks = projection.RunningTasks,
            failedTasks = projection.FailedTasks,
            totalTasks = projection.TotalTasks,
            retryCount = projection.RetryCount,
            failureReason = projection.FailureReason,
            eventType = evt.EventType,
            taskId = evt.TaskId,
            updatedAt = projection.UpdatedAt,
        };

    private static object AlertPayload(Alert alert) =>
        new
        {
            id = alert.Id,
            jobId = alert.JobId,
            taskId = alert.TaskId,
            type = alert.Type,
            severity = alert.Severity,
            message = alert.Message,
            createdAt = alert.CreatedAt,
        };

    /// <summary>
    /// Rebuild projections from Django's authoritative records. Best
    /// effort: a missing service user or unreachable Django means the
    /// service starts empty and builds purely from live events.
    /// </summary>
    private async Task SeedFromDjangoAsync(CancellationToken stoppingToken)
    {
        var email = _config["Telemetry:ServiceUserEmail"];
        var password = _config["Telemetry:ServiceUserPassword"];
        if (string.IsNullOrWhiteSpace(email) || string.IsNullOrWhiteSpace(password))
        {
            _logger.LogWarning(
                "No telemetry service user configured; skipping Django seeding (live events only)");
            return;
        }

        var token = await _django.LoginAsync(email, password, stoppingToken);
        if (token is null)
        {
            _logger.LogWarning("Django login failed for telemetry service user; skipping seeding");
            return;
        }

        var jobs = await _django.ListJobsAsync(token, stoppingToken);
        var seeded = 0;
        foreach (var job in jobs)
        {
            try
            {
                var tasks = await _django.GetTasksAsync(job.Id, token, stoppingToken);
                var events = await _django.GetEventsAsync(job.Id, token, stoppingToken);
                var result = await _django.GetResultAsync(job.Id, token, stoppingToken);
                _store.SeedFromDjango(DjangoSeedMapper.Map(job, tasks, events, result));
                seeded++;
            }
            catch (Exception ex)
            {
                _logger.LogWarning(ex, "Failed to seed job {JobId} from Django", job.Id);
            }
        }

        _logger.LogInformation("Seeded {Count} jobs from Django", seeded);
    }
}
