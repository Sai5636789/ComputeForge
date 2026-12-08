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
import { ApiError, apiFetch } from "@/lib/api";
import type { Job, JobEvent, JobResult, JobTask } from "@/types/job";

const TERMINAL = ["COMPLETED", "FAILED", "CANCELLED", "TIMED_OUT"];

function formatDuration(ms: number | null): string {
  if (ms === null || ms === undefined) return "—";
  if (ms < 1000) return `${ms} ms`;
  return `${(ms / 1000).toFixed(1)} s`;
}

function formatTimestamp(iso: string | null): string {
  if (!iso) return "—";
  return new Date(iso).toLocaleString();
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
  const tasksQuery = useQuery({
    queryKey: ["job-tasks", id],
    queryFn: () => apiFetch<JobTask[]>(`/api/v1/jobs/${id}/tasks`),
  });
  const eventsQuery = useQuery({
    queryKey: ["job-events", id],
    queryFn: () => apiFetch<JobEvent[]>(`/api/v1/jobs/${id}/events`),
  });
  const resultQuery = useQuery({
    queryKey: ["job-result", id],
    queryFn: () => apiFetch<JobResult>(`/api/v1/jobs/${id}/result`),
    // Only fetch once the job reports a result id; otherwise the endpoint
    // honestly 404s and the browser logs a failed request for nothing.
    enabled: !!jobQuery.data?.result,
    retry: false,
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["job", id] });
    void queryClient.invalidateQueries({ queryKey: ["job-tasks", id] });
    void queryClient.invalidateQueries({ queryKey: ["job-events", id] });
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
  const tasks = tasksQuery.data ?? [];
  const events = eventsQuery.data ?? [];
  const result = resultQuery.data;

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
  const isActive = ["CREATED", "QUEUED", "SCHEDULING", "RUNNING", "AGGREGATING", "CANCELLING"].includes(job.status);

  return (
    <div className="space-y-6">
      {/* Status line */}
      <div>
        <div className="flex flex-wrap items-center gap-3">
          <h1 className="text-xl font-semibold">{job.name}</h1>
          <JobStatusBadge status={job.status} />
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
        </div>
      </div>

      {/* Progress hero */}
      <Card>
        <CardContent className="pt-4">
          <div className="flex items-baseline justify-between">
            <p className="text-[13px] font-medium text-cf-text">Progress</p>
            <p className="tnum font-mono text-sm text-cf-text-secondary">
              {job.progress.toFixed(0)}% &middot; {job.task_count}{" "}
              {job.task_count === 1 ? "task" : "tasks"}
            </p>
          </div>
          <ProgressBar value={job.progress} className="mt-2" />
          <div className="mt-3 grid grid-cols-2 gap-4 text-[13px] sm:grid-cols-4">
            <div>
              <p className="text-xs text-cf-text-muted">Samples</p>
              <p className="tnum mt-0.5 font-mono">{job.parameters.samples.toLocaleString()}</p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Workers</p>
              <p className="tnum mt-0.5 font-mono">{job.execution.workers}</p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Threads / worker</p>
              <p className="tnum mt-0.5 font-mono">{job.execution.threadsPerWorker}</p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Timeout</p>
              <p className="tnum mt-0.5 font-mono">{job.execution.timeoutSeconds}s</p>
            </div>
          </div>
        </CardContent>
      </Card>

      {/* Result */}
      {result && (
        <Card>
          <CardHeader>
            <CardTitle>Result</CardTitle>
          </CardHeader>
          <CardContent>
            <div className="grid grid-cols-2 gap-4 text-[13px] sm:grid-cols-4">
              <div>
                <p className="text-xs text-cf-text-muted">Estimated π</p>
                <p className="tnum mt-0.5 font-mono text-base">{result.estimated_pi.toFixed(8)}</p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Absolute error</p>
                <p className="tnum mt-0.5 font-mono text-base">{result.absolute_error.toExponential(3)}</p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Total samples</p>
                <p className="tnum mt-0.5 font-mono text-base">{result.total_samples.toLocaleString()}</p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Compute duration</p>
                <p className="tnum mt-0.5 font-mono text-base">
                  {formatDuration(result.compute_duration_ms)}
                </p>
              </div>
            </div>
          </CardContent>
        </Card>
      )}

      {/* Tasks */}
      <Card>
        <CardHeader>
          <CardTitle>Tasks ({tasks.length})</CardTitle>
        </CardHeader>
        {tasksQuery.isLoading ? (
          <div className="space-y-2 px-4 py-4">
            <Skeleton className="h-9 w-full" />
            <Skeleton className="h-9 w-full" />
          </div>
        ) : tasks.length === 0 ? (
          <p className="px-4 py-6 text-[13px] text-cf-text-muted">No tasks yet.</p>
        ) : (
          <div className="divide-y divide-cf-border">
            {tasks.map((task) => (
              <div key={task.id} className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5 text-[13px]">
                <div className="flex items-center gap-3">
                  <span className="font-mono text-xs text-cf-text-muted">
                    task-{task.partition_index}
                  </span>
                  <TaskStatusBadge status={task.status} />
                </div>
                <div className="flex items-center gap-4 font-mono text-xs text-cf-text-muted">
                  <span>{task.samples.toLocaleString()} samples</span>
                  <span>seed {task.seed}</span>
                  <span>attempt {task.attempt}</span>
                  {task.k8s_job_name && <span>{task.k8s_job_name}</span>}
                </div>
              </div>
            ))}
          </div>
        )}
      </Card>

      {/* Event timeline */}
      <Card>
        <CardHeader>
          <CardTitle>Event timeline</CardTitle>
        </CardHeader>
        {eventsQuery.isLoading ? (
          <div className="space-y-2 px-4 py-4">
            <Skeleton className="h-6 w-full" />
            <Skeleton className="h-6 w-full" />
          </div>
        ) : events.length === 0 ? (
          <p className="px-4 py-6 text-[13px] text-cf-text-muted">No events recorded yet.</p>
        ) : (
          <div className="px-4 py-3">
            <ol className="relative space-y-4 border-l border-cf-border pl-5">
              {events.map((event) => (
                <li key={event.id} className="relative">
                  <span className="absolute -left-[26px] top-1.5 h-2 w-2 rounded-full border border-cf-border bg-cf-surface" />
                  <p className="text-[13px] font-medium text-cf-text">{event.event_type}</p>
                  <p className="font-mono text-xs text-cf-text-faint">
                    {new Date(event.created_at).toLocaleTimeString()} · seq {event.sequence} ·{" "}
                    {event.source}
                  </p>
                </li>
              ))}
            </ol>
          </div>
        )}
      </Card>
    </div>
  );
}
