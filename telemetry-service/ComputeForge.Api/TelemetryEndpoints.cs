// Telemetry REST API. Every per-job endpoint verifies ownership
// against Django with the caller's own JWT: Django answers 404 for
// unknown jobs and other users' jobs, and this service answers 404
// the same way (never 403, matching Django's convention). If Django
// is unreachable, ownership cannot be verified and the endpoint
// fails closed with 503 — it never serves another user's data.

using System.Text.Json;
using ComputeForge.Core;
using ComputeForge.Infrastructure;

namespace ComputeForge.Api;

public static class TelemetryEndpoints
{
    public static void MapTelemetryEndpoints(this IEndpointRouteBuilder app)
    {
        app.MapGet("/health", (TelemetryStore store, NatsEventConsumer consumer) =>
        {
            var nats = consumer.IsConnected ? "ok" : "down";
            return Results.Ok(new
            {
                status = nats == "ok" ? "ok" : "degraded",
                service = "computeforge-telemetry",
                checks = new { nats },
                trackedJobs = store.TrackedJobCount,
            });
        });

        var telemetry = app.MapGroup("/api/v1/telemetry").RequireAuthorization();

        telemetry.MapGet("/jobs/{jobId:guid}", async (
            Guid jobId, HttpContext http, TelemetryStore store, DjangoClient django) =>
        {
            var (projection, error) = await LoadProjectionAsync(jobId, http, store, django);
            return error is not null
                ? error
                : Results.Ok(TelemetryDtos.FromProjection(projection!));
        });

        telemetry.MapGet("/jobs/{jobId:guid}/timeline", async (
            Guid jobId, HttpContext http, TelemetryStore store, DjangoClient django) =>
        {
            var (projection, error) = await LoadProjectionAsync(jobId, http, store, django);
            if (error is not null)
            {
                return error;
            }

            var events = projection!.Timeline
                .OrderByDescending(e => e.Timestamp)
                .Take(200)
                .Select(TelemetryDtos.FromEvent)
                .ToList();
            return Results.Ok(new { jobId, events });
        });

        telemetry.MapGet("/jobs/{jobId:guid}/summary", async (
            Guid jobId, HttpContext http, TelemetryStore store, DjangoClient django) =>
        {
            var (projection, error) = await LoadProjectionAsync(jobId, http, store, django);
            return error is not null
                ? error
                : Results.Ok(TelemetryDtos.Summary(projection!));
        });

        telemetry.MapGet("/jobs/{jobId:guid}/alerts", async (
            Guid jobId, HttpContext http, TelemetryStore store, DjangoClient django) =>
        {
            var (projection, error) = await LoadProjectionAsync(jobId, http, store, django);
            if (error is not null)
            {
                return error;
            }

            var alerts = store.GetAlerts(jobId).Select(TelemetryDtos.FromAlert).ToList();
            return Results.Ok(new { jobId = projection!.JobId, alerts });
        });

        telemetry.MapGet("/alerts", async (
            HttpContext http, TelemetryStore store, DjangoClient django) =>
        {
            var token = GetBearerToken(http);
            if (token is null)
            {
                return Results.Unauthorized();
            }

            // Alerts are only meaningful for the caller's own jobs.
            var jobs = await django.ListJobsAsync(token, http.RequestAborted);
            var owned = jobs.Select(j => j.Id).ToHashSet();
            var alerts = store.GetAlerts()
                .Where(a => owned.Contains(a.JobId))
                .Take(100)
                .Select(TelemetryDtos.FromAlert)
                .ToList();
            return Results.Ok(new { alerts });
        });

        telemetry.MapGet("/cluster", async (IHttpClientFactory httpFactory, IConfiguration config) =>
        {
            // The orchestrator is the only service that knows the cluster.
            // This endpoint proxies its health; when the orchestrator is
            // unreachable the cluster state is honestly "unknown".
            var baseUrl = (config["Orchestrator:BaseUrl"] ?? "http://localhost:8081").TrimEnd('/');
            try
            {
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(3));
                var client = httpFactory.CreateClient("orchestrator");
                using var response = await client.GetAsync($"{baseUrl}/health", timeout.Token);
                if (!response.IsSuccessStatusCode)
                {
                    return Results.Ok(new
                    {
                        kubernetes = "unknown",
                        reachable = false,
                        reason = $"Orchestrator answered {(int)response.StatusCode}.",
                    });
                }

                var body = await response.Content.ReadFromJsonAsync<JsonElement>();
                return Results.Ok(new
                {
                    kubernetes = body.TryGetProperty("kubernetes", out var k8s)
                        ? k8s.GetString() ?? "unknown"
                        : "unknown",
                    reachable = true,
                    nats = body.TryGetProperty("nats", out var nats) ? nats.GetString() : null,
                    activeJobs = body.TryGetProperty("active_jobs", out var active)
                        ? active.GetInt32() : (int?)null,
                    trackedJobs = body.TryGetProperty("tracked_jobs", out var tracked)
                        ? tracked.GetInt32() : (int?)null,
                    admissionRunningJobs = body.TryGetProperty("admission_running_jobs", out var ar)
                        ? ar.GetInt32() : (int?)null,
                    admissionQueuedJobs = body.TryGetProperty("admission_queued_jobs", out var aq)
                        ? aq.GetInt32() : (int?)null,
                    reason = (string?)null,
                });
            }
            catch (Exception ex)
            {
                return Results.Ok(new
                {
                    kubernetes = "unknown",
                    reachable = false,
                    reason = $"Orchestrator unreachable: {ex.Message}",
                });
            }
        });
    }

    /// <summary>
    /// Load a projection, verifying ownership with Django first. Seeds
    /// from Django when the store has not seen the job yet (restart
    /// recovery). Returns (projection, null) on success or (null, error
    /// result) with the right status: 404 unknown/not-owned, 503 when
    /// Django cannot be reached to verify ownership.
    /// </summary>
    private static async Task<(JobProjection? Projection, IResult? Error)> LoadProjectionAsync(
        Guid jobId, HttpContext http, TelemetryStore store, DjangoClient django)
    {
        var token = GetBearerToken(http);
        if (token is null)
        {
            return (null, Results.Unauthorized());
        }

        JobProjection? projection;
        var (job, access) = await django.GetJobWithAccessAsync(jobId, token, http.RequestAborted);
        if (access == DjangoClient.DjangoAccess.Unreachable)
        {
            return (null, Results.Problem(
                title: "Ownership could not be verified",
                detail: "Django is unreachable.",
                statusCode: StatusCodes.Status503ServiceUnavailable));
        }

        if (job is null)
        {
            return (null, Results.NotFound(new
            {
                error = new
                {
                    code = "not_found",
                    message = $"No job {jobId} accessible to this user.",
                },
            }));
        }

        projection = store.GetJob(jobId);
        if (projection is null || projection.TotalTasks == 0 || projection.TotalSamples == 0)
        {
            // Seed (or enrich) from Django. Enrichment matters for jobs
            // the live event stream never fully describes: Django
            // records JOB_SUBMITTED/JOB_QUEUED locally and never
            // publishes them to the events stream, and a job that fails
            // at scheduling never gets TASK_CREATED events — so a
            // live-only projection would show 0 tasks and 0 samples.
            // Seeding never overwrites live state (see TelemetryStore).
            var tasks = await django.GetTasksAsync(jobId, token, http.RequestAborted);
            var events = await django.GetEventsAsync(jobId, token, http.RequestAborted);
            var result = await django.GetResultAsync(jobId, token, http.RequestAborted);
            projection = store.SeedFromDjango(DjangoSeedMapper.Map(job, tasks, events, result));
        }

        return (projection, null);
    }

    private static string? GetBearerToken(HttpContext http)
    {
        var header = http.Request.Headers.Authorization.FirstOrDefault();
        return header is not null && header.StartsWith("Bearer ", StringComparison.OrdinalIgnoreCase)
            ? header["Bearer ".Length..]
            : null;
    }
}
