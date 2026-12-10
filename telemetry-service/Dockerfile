# syntax=docker/dockerfile:1
# ComputeForge telemetry service — ASP.NET Core 10, SignalR + NATS.
# Multi-arch images (linux/amd64, linux/arm64) are supported by the
# official .NET images; build for the target platform, no emulation.
# Docker build is Mac-side (containers cannot run in this VM).

FROM mcr.microsoft.com/dotnet/sdk:10.0 AS build
WORKDIR /src
COPY ComputeForge.sln ./
COPY ComputeForge.Api/ComputeForge.Api.csproj ComputeForge.Api/
COPY ComputeForge.Core/ComputeForge.Core.csproj ComputeForge.Core/
COPY ComputeForge.Infrastructure/ComputeForge.Infrastructure.csproj ComputeForge.Infrastructure/
RUN dotnet restore ComputeForge.Api/ComputeForge.Api.csproj
COPY . .
RUN dotnet publish ComputeForge.Api/ComputeForge.Api.csproj -c Release -o /app/publish --no-restore

FROM mcr.microsoft.com/dotnet/aspnet:10.0 AS runtime
WORKDIR /app
USER app
EXPOSE 5000
ENV ASPNETCORE_URLS=http://+:5000
COPY --from=build /app/publish ./
ENTRYPOINT ["dotnet", "ComputeForge.Api.dll"]
