// Telemetry service entry point.
//
// Authentication: Django-issued JWTs, validated with the same HMAC
// secret Django signs with. The secret comes from the JWT_SECRET_KEY
// environment variable (same name Django uses) or Jwt:SigningKey.
// If neither is configured the service refuses to start — an
// unauthenticated telemetry service is worse than a stopped one.
//
// Tokens travel in the Authorization: Bearer header only, never in
// query parameters or URLs. The browser SignalR client therefore
// connects with the LongPolling transport, which carries the header;
// a WebSocket handshake cannot, and the SSE transport is
// EventSource-based, which also cannot send headers.
//
// The service listens on http://127.0.0.1:5000 locally; in
// Kubernetes it listens on http://+:5000 (see the image and manifest).

using System.Net;
using System.Net.Sockets;
using System.Text;
using ComputeForge.Api;
using ComputeForge.Core;
using ComputeForge.Infrastructure;
using Microsoft.AspNetCore.Authentication.JwtBearer;
using Microsoft.IdentityModel.Tokens;

var builder = WebApplication.CreateBuilder(args);

var signingKey = builder.Configuration["JWT_SECRET_KEY"]
    ?? builder.Configuration["Jwt:SigningKey"];
if (string.IsNullOrEmpty(signingKey))
{
    throw new InvalidOperationException(
        "Telemetry cannot start: set JWT_SECRET_KEY (same value Django signs with) " +
        "or Jwt:SigningKey.");
}

builder.Services.AddSingleton<TelemetryStore>();
// Service-to-service loopback calls must never go through the
// egress proxy: the proxy env vars are set in this VM, and .NET's
// HttpClient honors them by default. Loopback traffic is dialed on a
// plain IPv4 socket: in this sandbox a dual-mode socket dialing
// 127.0.0.1 gets redirected to the egress proxy, which rejects it
// ("other_tcp" is denied). Non-loopback hosts connect normally, so
// the same handler works in Kubernetes (service DNS names).
SocketsHttpHandler LoopbackHandler() => new()
{
    UseProxy = false,
    ConnectCallback = async (context, cancellationToken) =>
    {
        var host = context.DnsEndPoint.Host;
        if (host is "localhost" or "127.0.0.1")
        {
            var socket = new Socket(
                AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp);
            try
            {
                await socket.ConnectAsync(
                    IPAddress.Loopback, context.DnsEndPoint.Port, cancellationToken);
                return new NetworkStream(socket, ownsSocket: true);
            }
            catch
            {
                socket.Dispose();
                throw;
            }
        }

        var fallback = new Socket(SocketType.Stream, ProtocolType.Tcp);
        try
        {
            await fallback.ConnectAsync(context.DnsEndPoint, cancellationToken);
            return new NetworkStream(fallback, ownsSocket: true);
        }
        catch
        {
            fallback.Dispose();
            throw;
        }
    },
};

builder.Services.AddHttpClient<DjangoClient>()
    .ConfigurePrimaryHttpMessageHandler(LoopbackHandler);
builder.Services.AddSingleton<ITelemetryBroadcaster, TelemetryBroadcaster>();
builder.Services.AddSingleton<NatsEventConsumer>();
builder.Services.AddHostedService(sp => sp.GetRequiredService<NatsEventConsumer>());
builder.Services.AddHostedService<AlertSweepService>();
builder.Services.AddHttpClient("orchestrator", client =>
{
    client.Timeout = TimeSpan.FromSeconds(5);
})
.ConfigurePrimaryHttpMessageHandler(LoopbackHandler);

builder.Services.AddSignalR();
builder.Services.AddAuthentication(JwtBearerDefaults.AuthenticationScheme)
    .AddJwtBearer(options =>
    {
        options.TokenValidationParameters = new TokenValidationParameters
        {
            ValidateIssuerSigningKey = true,
            IssuerSigningKey = new SymmetricSecurityKey(Encoding.UTF8.GetBytes(signingKey)),
            ValidateIssuer = false,
            ValidateAudience = false,
            ValidateLifetime = true,
            ClockSkew = TimeSpan.FromMinutes(2),
            NameClaimType = "user_id",
        };
        // No OnMessageReceived override: tokens are read from the
        // Authorization header only (see the note at the top of file).
    });
builder.Services.AddAuthorization();

builder.Services.AddCors(options => options.AddPolicy("frontend", policy => policy
    .WithOrigins(
        builder.Configuration.GetSection("Frontend:Origins").Get<string[]>()
            ?? ["http://127.0.0.1:3000", "http://localhost:3000"])
    .AllowAnyHeader()
    .AllowAnyMethod()
    .AllowCredentials()));

builder.Services.AddHealthChecks();

var app = builder.Build();

app.UseCors("frontend");
app.UseAuthentication();
app.UseAuthorization();

app.MapHub<TelemetryHub>("/hubs/telemetry");
app.MapTelemetryEndpoints();

app.Run();
