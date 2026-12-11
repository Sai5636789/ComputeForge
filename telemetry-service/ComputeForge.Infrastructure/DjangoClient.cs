// Read-only client for Django's authoritative records. Used for two
// things: (1) seeding telemetry projections after a restart, and
// (2) verifying job ownership for SignalR subscriptions and REST
// reads — Django answers 404 for unknown or other users' jobs, and
// the telemetry service treats 404 as "not accessible" (never 403).
// All calls are bounded (10s timeout, no retries).

using System.Net.Http.Headers;
using System.Net.Http.Json;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using Microsoft.Extensions.Configuration;

namespace ComputeForge.Infrastructure;

public sealed record DjangoJobDto(
    [property: JsonPropertyName("id")] Guid Id,
    [property: JsonPropertyName("name")] string? Name,
    [property: JsonPropertyName("algorithm")] string? Algorithm,
    [property: JsonPropertyName("parameters")] JsonElement Parameters,
    [property: JsonPropertyName("execution")] JsonElement Execution,
    [property: JsonPropertyName("status")] string Status,
    [property: JsonPropertyName("progress")] double Progress,
    [property: JsonPropertyName("created_at")] DateTimeOffset CreatedAt,
    [property: JsonPropertyName("started_at")] DateTimeOffset? StartedAt,
    [property: JsonPropertyName("completed_at")] DateTimeOffset? CompletedAt,
    [property: JsonPropertyName("failure_reason")] string? FailureReason,
    [property: JsonPropertyName("result")] Guid? ResultId);

public sealed record DjangoTaskDto(
    [property: JsonPropertyName("id")] Guid Id,
    [property: JsonPropertyName("partition_index")] int PartitionIndex,
    [property: JsonPropertyName("samples")] long Samples,
    [property: JsonPropertyName("status")] string Status,
    [property: JsonPropertyName("attempt")] int Attempt,
    [property: JsonPropertyName("started_at")] DateTimeOffset? StartedAt,
    [property: JsonPropertyName("completed_at")] DateTimeOffset? CompletedAt,
    [property: JsonPropertyName("error_message")] string? ErrorMessage,
    [property: JsonPropertyName("k8s_job_name")] string? K8sJobName,
    [property: JsonPropertyName("pod_name")] string? PodName);

public sealed record DjangoEventDto(
    [property: JsonPropertyName("event_id")] Guid EventId,
    [property: JsonPropertyName("event_type")] string EventType,
    [property: JsonPropertyName("task")] Guid? TaskId,
    [property: JsonPropertyName("sequence")] int Sequence,
    [property: JsonPropertyName("source")] string Source,
    [property: JsonPropertyName("payload")] JsonElement Payload,
    [property: JsonPropertyName("created_at")] DateTimeOffset CreatedAt);

public sealed record DjangoResultDto(
    [property: JsonPropertyName("estimated_pi")] double EstimatedPi,
    [property: JsonPropertyName("absolute_error")] double AbsoluteError,
    [property: JsonPropertyName("total_samples")] long TotalSamples,
    [property: JsonPropertyName("total_hits")] long TotalHits,
    [property: JsonPropertyName("workers")] int Workers,
    [property: JsonPropertyName("threads_per_worker")] int ThreadsPerWorker,
    [property: JsonPropertyName("compute_duration_ms")] long ComputeDurationMs,
    [property: JsonPropertyName("end_to_end_duration_ms")] long EndToEndDurationMs,
    [property: JsonPropertyName("task_results")] JsonElement TaskResults);

public sealed class DjangoClient
{
    private readonly HttpClient _http;
    private readonly string _baseUrl;

    public DjangoClient(HttpClient http, IConfiguration configuration)
    {
        _http = http;
        _http.Timeout = TimeSpan.FromSeconds(10);
        _baseUrl = (configuration["Django:BaseUrl"] ?? "http://localhost:8000").TrimEnd('/');
    }

    /// <summary>Log in as the telemetry service user; returns the access JWT or null.</summary>
    public async Task<string?> LoginAsync(string email, string password, CancellationToken ct)
    {
        try
        {
            // Serialize to a string first and send StringContent, which
            // sets Content-Length. PostAsJsonAsync streams JsonContent
            // with Transfer-Encoding: chunked, and Django's dev server
            // (wsgiref) does not decode chunked request bodies — the
            // login then fails with a 400 "both fields required" even
            // though the credentials are correct. (Gunicorn in the
            // cluster handles chunked bodies, but local dev runs
            // runserver, and this is the only POST the service makes
            // to Django.) Found in the final integration audit: the 400 response
            // was exactly 207 bytes, the both-fields-required body.
            var json = JsonSerializer.Serialize(new { email, password });
            using var content = new StringContent(json, Encoding.UTF8, "application/json");
            using var response = await _http.PostAsync(
                $"{_baseUrl}/api/v1/auth/login", content, ct);
            if (!response.IsSuccessStatusCode)
            {
                return null;
            }

            var body = await response.Content.ReadFromJsonAsync<JsonElement>(ct);
            return body.TryGetProperty("access", out var access)
                && access.ValueKind == JsonValueKind.String
                    ? access.GetString()
                    : null;
        }
        catch (Exception)
        {
            return null;
        }
    }

    public enum DjangoAccess
    {
        Ok,
        NotFound,
        Unreachable,
    }

    /// <summary>
    /// Fetch one job, distinguishing "not found / not owned" (404) from
    /// "Django unreachable". Callers fail closed on Unreachable.
    /// </summary>
    public async Task<(DjangoJobDto? Job, DjangoAccess Access)> GetJobWithAccessAsync(
        Guid jobId, string token, CancellationToken ct)
    {
        try
        {
            using var request = AuthorizedGet($"/api/v1/jobs/{jobId}", token);
            using var response = await _http.SendAsync(request, ct);
            if (response.StatusCode == System.Net.HttpStatusCode.NotFound)
            {
                return (null, DjangoAccess.NotFound);
            }

            if (!response.IsSuccessStatusCode)
            {
                return (null, DjangoAccess.Unreachable);
            }

            var job = await response.Content.ReadFromJsonAsync<DjangoJobDto>(ct);
            return (job, job is null ? DjangoAccess.Unreachable : DjangoAccess.Ok);
        }
        catch (Exception)
        {
            return (null, DjangoAccess.Unreachable);
        }
    }

    public async Task<DjangoJobDto?> GetJobAsync(Guid jobId, string token, CancellationToken ct)
    {
        var (job, _) = await GetJobWithAccessAsync(jobId, token, ct);
        return job;
    }

    /// <summary>First page (up to 100) of the caller's jobs, newest first.</summary>
    public async Task<IReadOnlyList<DjangoJobDto>> ListJobsAsync(string token, CancellationToken ct)
    {
        try
        {
            using var request = AuthorizedGet("/api/v1/jobs?page_size=100", token);
            using var response = await _http.SendAsync(request, ct);
            if (!response.IsSuccessStatusCode)
            {
                return [];
            }

            var body = await response.Content.ReadFromJsonAsync<JsonElement>(ct);
            if (!body.TryGetProperty("results", out var results)
                || results.ValueKind != JsonValueKind.Array)
            {
                return [];
            }

            var jobs = new List<DjangoJobDto>();
            foreach (var item in results.EnumerateArray())
            {
                var job = item.Deserialize<DjangoJobDto>();
                if (job is not null)
                {
                    jobs.Add(job);
                }
            }

            return jobs;
        }
        catch (Exception)
        {
            return [];
        }
    }

    public async Task<IReadOnlyList<DjangoTaskDto>> GetTasksAsync(Guid jobId, string token, CancellationToken ct)
    {
        try
        {
            using var request = AuthorizedGet($"/api/v1/jobs/{jobId}/tasks", token);
            using var response = await _http.SendAsync(request, ct);
            if (!response.IsSuccessStatusCode)
            {
                return [];
            }

            var tasks = await response.Content.ReadFromJsonAsync<List<DjangoTaskDto>>(ct);
            return tasks ?? [];
        }
        catch (Exception)
        {
            return [];
        }
    }

    public async Task<IReadOnlyList<DjangoEventDto>> GetEventsAsync(Guid jobId, string token, CancellationToken ct)
    {
        try
        {
            using var request = AuthorizedGet($"/api/v1/jobs/{jobId}/events", token);
            using var response = await _http.SendAsync(request, ct);
            if (!response.IsSuccessStatusCode)
            {
                return [];
            }

            var events = await response.Content.ReadFromJsonAsync<List<DjangoEventDto>>(ct);
            return events ?? [];
        }
        catch (Exception)
        {
            return [];
        }
    }

    public async Task<DjangoResultDto?> GetResultAsync(Guid jobId, string token, CancellationToken ct)
    {
        try
        {
            using var request = AuthorizedGet($"/api/v1/jobs/{jobId}/result", token);
            using var response = await _http.SendAsync(request, ct);
            if (!response.IsSuccessStatusCode)
            {
                return null;
            }

            return await response.Content.ReadFromJsonAsync<DjangoResultDto>(ct);
        }
        catch (Exception)
        {
            return null;
        }
    }

    private HttpRequestMessage AuthorizedGet(string path, string token)
    {
        var request = new HttpRequestMessage(HttpMethod.Get, _baseUrl + path);
        request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token);
        return request;
    }
}
