"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useParams } from "next/navigation";
import { useState } from "react";

import { JobStatusBadge, TaskStatusBadge } from "@/components/jobs/status-badge";
import Button from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import ErrorPanel from "@/components/ui/error-panel";
import ProgressBar from "@/components/ui/progress";
import Skeleton from "@/components/ui/skeleton";
import { useJobTelemetry } from "@/hooks/use-job-telemetry";
import { getTelemetryAlerts } from "@/lib/telemetry";
import { ApiError, apiFetch } from "@/lib/api";
import type { Job, JobResult } from "@/types/job";

const TERMINAL = ["COMPLETED", "FAILED", "CANCELLED", "TIMED_OUT"];

function formatDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return "—";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${(ms / 1000).toFixed(1)} s`;
}

function formatTimestamp(iso: string | null): string {
  if (!iso) return "—";
  return new Date(iso).toLocaleString();
}

function signalRPill(state: string) {
  switch (state) {
    case "connected":
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full border border-cf-border bg-cf-surface px-2 py-0.5 text-xs text-cf-success">
          <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-cf-success" />
          Live
        </span>
      );
    case "connecting":
    case "reconnecting":
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full border border-cf-border bg-cf-surface px-2 py-0.5 text-xs text-cf-text-muted">
          <span className="h-1.5 w-1.5 rounded-full bg-cf-text-muted" />
          {state === "connecting" ? "Connecting…" : "Reconnecting…"}
        </span>
      );
    case "unauthorized":
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full border border-cf-border bg-cf-surface px-2 py-0.5 text-xs text-cf-error">
          Live updates unavailable (not authorized)
        </span>
      );
    default:
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full border border-cf-border bg-cf-surface px-2 py-0.5 text-xs text-cf-text-muted">
          Live updates unavailable — polling
        </span>
      );
  }
}

export default function JobDetailPage() {
  const params = useParams();
  const id = params.id as string;
  const queryClient = useQueryClient();
  const [actionError, setActionError] = useState("");

  const jobQuery = useQuery({
    queryKey: ["job", id],
    queryFn: () => apiFetch<Job>(`/api/v1/jobs/${id}`),
    refetchInterval: (query) => {
      const data = query.state.data as Job | undefined;
      return data && !TERMINAL.includes(data.status) ? 3000 : false;
    },
  });
  const resultQuery = useQuery({
    queryKey: ["job-result", id],
    queryFn: () => apiFetch<JobResult>(`/api/v1/jobs/${id}/result`),
    enabled: !!jobQuery.data?.result,
    retry: false,
  });
  const alertsQuery = useQuery({
    queryKey: ["telemetry-alerts", id],
    queryFn: () => getTelemetryAlerts(id),
    retry: false,
  });

  // Live telemetry: REST snapshot + SignalR pushes into the same cache.
  const { telemetry, timeline, isLoading: telemetryLoading, signalRState } = useJobTelemetry(id);

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["job", id] });
    void queryClient.invalidateQueries({ queryKey: ["job-result", id] });
    void queryClient.invalidateQueries({ queryKey: ["telemetry-job", id] });
    void queryClient.invalidateQueries({ queryKey: ["telemetry-timeline", id] });
  };

  const cancelMutation = useMutation({
    mutationFn: () => apiFetch(`/api/v1/jobs/${id}/cancel`, { method: "POST" }),
    onSuccess: invalidate,
    onError: (err) => setActionError(err instanceof ApiError ? err.message : "Cancel failed."),
  });
  const rerunMutation = useMutation({
    mutationFn: () => apiFetch<Job>(`/api/v1/jobs/${id}/rerun`, { method: "POST" }),
    onSuccess: invalidate,
    onError: (err) => setActionError(err instanceof ApiError ? err.message : "Re-run failed."),
  });

  const job = jobQuery.data;
  const result = resultQuery.data;
  const alerts = alertsQuery.data ?? [];

  if (jobQuery.isLoading) {
    return (
      <div className="space-y-4">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-32 w-full" />
        <Skeleton className="h-48 w-full" />
      </div>
    );
  }

  if (jobQuery.isError || !job) {
    return (
      <ErrorPanel
        message="Could not load this job. It may not exist or you may not have access to it."
        onRetry={() => void jobQuery.refetch()}
      />
    );
  }

  const isTerminal = TERMINAL.includes(job.status);
  const isActive = ["CREATED", "QUEUED", "SCHEDULING", "RUNNING", "AGGREGATING", "CANCELLING"].includes(
    job.status,
  );

  // Live progress comes from telemetry (real sample counts); the
  // control-plane value is the fallback while telemetry loads.
  const progress = telemetry ? telemetry.progress : job.progress;
  const completedSamples = telemetry?.completedSamples ?? 0;
  const totalSamples = telemetry?.totalSamples ?? job.parameters.samples;
  const throughput = telemetry?.throughputSamplesPerSec ?? null;
  const elapsedMs = telemetry?.elapsedMs ?? null;
  const tasks = telemetry?.tasks ?? [];
  const telemetryResult = telemetry?.result ?? null;
  const events = [...timeline].sort(
    (a, b) => new Date(a.timestamp).getTime() - new Date(b.timestamp).getTime(),
  );

  const downloadResult = () => {
    const payload = {
      job: { id: job.id, name: job.name, algorithm: job.algorithm, status: job.status },
      result: telemetryResult ?? result ?? null,
      telemetry: telemetry ?? null,
    };
    const blob = new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `computeforge-job-${job.id}.json`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="space-y-6">
      {/* Status line */}
      <div>
        <div className="flex flex-wrap items-center gap-3">
          <h1 className="text-xl font-semibold">{job.name}</h1>
          <JobStatusBadge status={job.status} />
          {signalRPill(signalRState)}
        </div>
        <p className="mt-1 font-mono text-xs text-cf-text-faint">{job.id}</p>
        <div className="mt-3 flex flex-wrap gap-x-6 gap-y-1 text-[13px] text-cf-text-muted">
          <span>
            Algorithm <span className="font-mono text-cf-text-secondary">{job.algorithm}</span>
          </span>
          <span>
            Mode <span className="font-mono text-cf-text-secondary">{job.execution.mode}</span>
          </span>
          <span>
            Created <span className="text-cf-text-secondary">{formatTimestamp(job.created_at)}</span>
          </span>
          <span>
            Started <span className="text-cf-text-secondary">{formatTimestamp(job.started_at)}</span>
          </span>
          <span>
            Completed <span className="text-cf-text-secondary">{formatTimestamp(job.completed_at)}</span>
          </span>
        </div>
        {job.failure_reason && (
          <p className="mt-3 rounded-md border border-cf-error bg-cf-error-bg px-3 py-2 text-[13px] text-cf-error">
            {job.failure_reason}
          </p>
        )}
        {actionError && (
          <p className="mt-3 rounded-md border border-cf-error bg-cf-error-bg px-3 py-2 text-[13px] text-cf-error">
            {actionError}
          </p>
        )}
        <div className="mt-4 flex gap-2">
          {isActive && (
            <Button
              variant="destructive-outline"
              onClick={() => cancelMutation.mutate()}
              disabled={cancelMutation.isPending}
            >
              {cancelMutation.isPending ? "Cancelling…" : "Cancel Job"}
            </Button>
          )}
          {isTerminal && (
            <Button
              variant="secondary"
              onClick={() => rerunMutation.mutate()}
              disabled={rerunMutation.isPending}
            >
              {rerunMutation.isPending ? "Re-running…" : "Re-run Job"}
            </Button>
          )}
          {(telemetryResult || result) && <Button variant="secondary" onClick={downloadResult}>Download result JSON</Button>}
        </div>
      </div>

      {/* Alerts for this job */}
      {alerts.length > 0 && (
        <div className="space-y-2">
          {alerts.map((alert) => (
            <p
              key={alert.id}
              className={`rounded-md border px-3 py-2 text-[13px] ${
                alert.severity === "error"
                  ? "border-cf-error bg-cf-error-bg text-cf-error"
                  : "border-cf-warning bg-cf-warning-bg text-cf-warning"
              }`}
            >
              <span className="font-medium">{alert.type}:</span> {alert.message}
            </p>
          ))}
        </div>
      )}

      {/* Progress hero — live from telemetry sample counts */}
      <Card>
        <CardContent className="pt-4">
          <div className="flex items-baseline justify-between">
            <p className="text-[13px] font-medium text-cf-text">Progress</p>
            <p className="tnum font-mono text-sm text-cf-text-secondary">
              {progress.toFixed(1)}% &middot; {completedSamples.toLocaleString()} /{" "}
              {totalSamples.toLocaleString()} samples
            </p>
          </div>
          <ProgressBar value={progress} className="mt-2" />
          <div className="mt-3 grid grid-cols-2 gap-4 text-[13px] sm:grid-cols-4">
            <div>
              <p className="text-xs text-cf-text-muted">Throughput</p>
              <p className="tnum mt-0.5 font-mono">
                {throughput === null ? "—" : `${Math.round(throughput).toLocaleString()} samples/s`}
              </p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Elapsed</p>
              <p className="tnum mt-0.5 font-mono">{formatDuration(elapsedMs)}</p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Tasks</p>
              <p className="tnum mt-0.5 font-mono">
                {telemetry ? `${telemetry.completedTasks} done · ${telemetry.runningTasks} running · ${telemetry.failedTasks} failed` : `${job.task_count} tasks`}
              </p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Retries</p>
              <p className="tnum mt-0.5 font-mono">{telemetry?.retryCount ?? 0}</p>
            </div>
          </div>
          {telemetryLoading && (
            <p className="mt-3 text-xs text-cf-text-faint">Loading live telemetry…</p>
          )}
        </CardContent>
      </Card>

      {/* Result */}
      {(telemetryResult || result) && (
        <Card>
          <CardHeader>
            <CardTitle>Result</CardTitle>
          </CardHeader>
          <CardContent>
            <div className="grid grid-cols-2 gap-4 text-[13px] sm:grid-cols-4">
              <div>
                <p className="text-xs text-cf-text-muted">Estimated π</p>
                <p className="tnum mt-0.5 font-mono text-base">
                  {(telemetryResult?.estimatedPi ?? result?.estimated_pi ?? 0).toFixed(8)}
                </p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Absolute error</p>
                <p className="tnum mt-0.5 font-mono text-base">
                  {(telemetryResult?.absoluteError ?? result?.absolute_error ?? 0).toExponential(3)}
                </p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Total samples</p>
                <p className="tnum mt-0.5 font-mono text-base">
                  {(telemetryResult?.totalSamples ?? result?.total_samples ?? 0).toLocaleString()}
                </p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Compute duration</p>
                <p className="tnum mt-0.5 font-mono text-base">
                  {formatDuration(telemetryResult?.computeDurationMs ?? result?.compute_duration_ms ?? null)}
                </p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Workers</p>
                <p className="tnum mt-0.5 font-mono text-base">
                  {telemetryResult?.workers ?? result?.workers ?? "—"}
                </p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">End-to-end duration</p>
                <p className="tnum mt-0.5 font-mono text-base">
                  {formatDuration(telemetryResult?.endToEndDurationMs ?? result?.end_to_end_duration_ms ?? null)}
                </p>
              </div>
            </div>
            {telemetryResult && telemetryResult.taskResults.length > 0 && (
              <div className="mt-4">
                <p className="text-xs font-medium text-cf-text-muted">Per-task results</p>
                <div className="mt-2 divide-y divide-cf-border rounded-md border border-cf-border">
                  {telemetryResult.taskResults.map((tr, i) => (
                    <div key={i} className="flex flex-wrap gap-x-4 gap-y-1 px-3 py-2 font-mono text-xs text-cf-text-muted">
                      <span>task {i}</span>
                      <span>π {(tr as Record<string, unknown>)["estimatedPi"] as number}</span>
                      <span>
                        {((tr as Record<string, unknown>)["samples"] as number)?.toLocaleString()} samples
                      </span>
                      <span>
                        {((tr as Record<string, unknown>)["hits"] as number)?.toLocaleString()} hits
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            )}
          </CardContent>
        </Card>
      )}

      {/* Tasks — live from telemetry */}
      <Card>
        <CardHeader>
          <CardTitle>Tasks ({tasks.length})</CardTitle>
        </CardHeader>
        {telemetryLoading && tasks.length === 0 ? (
          <div className="space-y-2 px-4 py-4">
            <Skeleton className="h-9 w-full" />
            <Skeleton className="h-9 w-full" />
          </div>
        ) : tasks.length === 0 ? (
          <p className="px-4 py-6 text-[13px] text-cf-text-muted">
            No tasks yet. Tasks appear here as the orchestrator creates them.
          </p>
        ) : (
          <div className="divide-y divide-cf-border">
            {tasks.map((task) => {
              const taskProgress =
                task.samples > 0 ? (task.completedSamples / task.samples) * 100 : 0;
              return (
                <div key={task.taskId} className="px-4 py-3">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-[13px]">
                    <div className="flex items-center gap-3">
                      <span className="font-mono text-xs text-cf-text-muted">
                        task-{task.partitionIndex}
                      </span>
                      <TaskStatusBadge status={task.status as never} />
                      {task.attempt > 1 && (
                        <span className="text-xs text-cf-text-muted">attempt {task.attempt}</span>
                      )}
                    </div>
                    <div className="flex items-center gap-4 font-mono text-xs text-cf-text-muted">
                      <span>
                        {task.completedSamples.toLocaleString()} / {task.samples.toLocaleString()} samples
                      </span>
                      {task.k8sJobName && <span>{task.k8sJobName}</span>}
                      {task.podName && <span>{task.podName}</span>}
                      {task.computeDurationMs !== null && (
                        <span>{formatDuration(task.computeDurationMs)}</span>
                      )}
                    </div>
                  </div>
                  {task.status === "RUNNING" && (
                    <ProgressBar value={taskProgress} className="mt-2" />
                  )}
                  {task.errorMessage && (
                    <p className="mt-2 text-xs text-cf-error">{task.errorMessage}</p>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </Card>

      {/* Event timeline — live from telemetry, with elapsed time per step */}
      <Card>
        <CardHeader>
          <CardTitle>Event timeline</CardTitle>
        </CardHeader>
        {events.length === 0 ? (
          <p className="px-4 py-6 text-[13px] text-cf-text-muted">No events recorded yet.</p>
        ) : (
          <div className="px-4 py-3">
            <ol className="relative space-y-4 border-l border-cf-border pl-5">
              {events.map((event, i) => {
                const prev = i > 0 ? events[i - 1] : null;
                const stepMs = prev
                  ? new Date(event.timestamp).getTime() - new Date(prev.timestamp).getTime()
                  : null;
                return (
                  <li key={event.eventId} className="relative">
                    <span className="absolute -left-[26px] top-1.5 h-2 w-2 rounded-full border border-cf-border bg-cf-surface" />
                    <p className="text-[13px] font-medium text-cf-text">{event.eventType}</p>
                    <p className="font-mono text-xs text-cf-text-faint">
                      {new Date(event.timestamp).toLocaleTimeString()}
                      {stepMs !== null && ` · +${formatDuration(stepMs)}`}
                      {event.sequence !== null && ` · seq ${event.sequence}`} · {event.source}
                    </p>
                  </li>
                );
              })}
            </ol>
          </div>
        )}
      </Card>
    </div>
  );
}
