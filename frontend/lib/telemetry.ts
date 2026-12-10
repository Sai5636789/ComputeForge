// Telemetry REST client (C# service, port 5000). Reuses apiFetch's
// auth handling (Bearer token, refresh on 401) with the telemetry
// base URL. All data here is real aggregated telemetry; when the
// service is unreachable the calls throw and the UI shows an error
// state — never fabricated numbers.

import { apiFetch } from "@/lib/api";
import type {
  ClusterHealth,
  TelemetryAlert,
  TelemetryEvent,
  TelemetryJob,
  TelemetrySummary,
} from "@/types/telemetry";

export const TELEMETRY_URL =
  process.env.NEXT_PUBLIC_TELEMETRY_URL ?? "http://127.0.0.1:5000";

export async function telemetryFetch<T>(path: string, init: RequestInit = {}): Promise<T> {
  return apiFetch<T>(path, init, TELEMETRY_URL);
}

export async function getTelemetryJob(jobId: string): Promise<TelemetryJob> {
  return telemetryFetch<TelemetryJob>(`/api/v1/telemetry/jobs/${jobId}`);
}

export async function getTelemetryTimeline(jobId: string): Promise<TelemetryEvent[]> {
  const data = await telemetryFetch<{ jobId: string; events: TelemetryEvent[] }>(
    `/api/v1/telemetry/jobs/${jobId}/timeline`,
  );
  return data.events;
}

export async function getTelemetrySummary(jobId: string): Promise<TelemetrySummary> {
  return telemetryFetch<TelemetrySummary>(`/api/v1/telemetry/jobs/${jobId}/summary`);
}

export async function getTelemetryAlerts(jobId?: string): Promise<TelemetryAlert[]> {
  if (jobId) {
    const data = await telemetryFetch<{ jobId: string; alerts: TelemetryAlert[] }>(
      `/api/v1/telemetry/jobs/${jobId}/alerts`,
    );
    return data.alerts;
  }
  const data = await telemetryFetch<{ alerts: TelemetryAlert[] }>("/api/v1/telemetry/alerts");
  return data.alerts;
}

export async function getClusterHealth(): Promise<ClusterHealth> {
  return telemetryFetch<ClusterHealth>("/api/v1/telemetry/cluster");
}

export async function telemetryHealth(): Promise<{
  status: string;
  checks: { nats: string };
  trackedJobs: number;
}> {
  const res = await fetch(`${TELEMETRY_URL}/health`);
  const data = (await res.json()) as {
    status: string;
    checks: { nats: string };
    trackedJobs: number;
  };
  if (!res.ok) throw new Error("Telemetry health check failed");
  return data;
}
