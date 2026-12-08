// ComputeForge telemetry service — ASP.NET Core API + SignalR.
//
// Day 1: service skeleton with health and telemetry endpoints returning
// real aggregated state (empty until events arrive — never fabricated).
// The NATS background consumer, SignalR hub, and alert engine land in
// the telemetry milestone.

var builder = WebApplication.CreateBuilder(args);

builder.Services.AddHealthChecks();
builder.Services.AddControllers();
builder.Services.AddEndpointsApiExplorer();

var app = builder.Build();

app.MapHealthChecks("/health");

app.MapGet("/api/v1/telemetry/jobs/{jobId:guid}", (Guid jobId) =>
{
    // No telemetry projections exist yet (Day 4 adds the NATS consumer).
    // Return 404 with a real reason rather than an empty projection.
    return Results.NotFound(new
    {
        error = new
        {
            code = "not_found",
            message = $"No telemetry recorded for job {jobId} yet.",
        },
    });
});

app.MapGet("/", () => Results.Ok(new { service = "computeforge-telemetry", status = "ok" }));

app.Run();
