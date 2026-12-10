"use client";

import { useQuery } from "@tanstack/react-query";
import Link from "next/link";

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import ErrorPanel from "@/components/ui/error-panel";
import Skeleton from "@/components/ui/skeleton";
import { TaskStatusBadge } from "@/components/jobs/status-badge";
import { getClusterHealth } from "@/lib/telemetry";
import { apiFetch } from "@/lib/api";
import type { Job, JobTask } from "@/types/job";

export default function WorkersPage() {
  const clusterQuery = useQuery({
    queryKey: ["cluster-health"],
    queryFn: getClusterHealth,
    retry: false,
  });
  const jobsQuery = useQuery({
    queryKey: ["jobs-recent-workers"],
    queryFn: () => apiFetch<{ results: Job[] }>("/api/v1/jobs?page_size=5"),
  });

  const jobs = jobsQuery.data?.results ?? [];
  const jobIds = jobs.map((j) => j.id).join(",");
  const tasksQuery = useQuery({
    queryKey: ["worker-tasks", jobIds],
    queryFn: async () => {
      const lists = await Promise.all(
        jobs.map((job) => apiFetch<JobTask[]>(`/api/v1/jobs/${job.id}/tasks`)),
      );
      return lists.flatMap((tasks, i) =>
        tasks.map((task) => ({ task, job: jobs[i] })),
      );
    },
    enabled: jobs.length > 0,
    retry: false,
  });

  const cluster = clusterQuery.data;
  const rows = tasksQuery.data ?? [];

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-semibold">Workers</h1>
        <p className="mt-1 text-[13px] text-cf-text-muted">
          C++ workers run as Kubernetes Jobs — one per task partition. This page shows
          real worker tasks from your recent jobs; nothing here is invented.
        </p>
      </div>

      <Card>
        <CardHeader>
          <CardTitle>Cluster</CardTitle>
        </CardHeader>
        <CardContent>
          {clusterQuery.isLoading ? (
            <Skeleton className="h-6 w-48" />
          ) : clusterQuery.isError || !cluster ? (
            <p className="text-[13px] text-cf-text-muted">
              Cluster state is unavailable — the telemetry service is not reachable.
            </p>
          ) : (
            <div className="grid grid-cols-2 gap-4 text-[13px] sm:grid-cols-4">
              <div>
                <p className="text-xs text-cf-text-muted">Kubernetes</p>
                <p className="mt-1 font-mono text-lg capitalize">{cluster.kubernetes}</p>
                {cluster.reason && (
                  <p className="mt-1 text-xs text-cf-text-faint">{cluster.reason}</p>
                )}
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">NATS JetStream</p>
                <p className="mt-1 font-mono text-lg">{cluster.nats ?? "—"}</p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Active jobs</p>
                <p className="tnum mt-1 font-mono text-lg">{cluster.activeJobs ?? "—"}</p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Admission queue</p>
                <p className="tnum mt-1 font-mono text-lg">{cluster.admissionQueuedJobs ?? "—"}</p>
              </div>
            </div>
          )}
          {cluster?.kubernetes === "unavailable" && (
            <p className="mt-3 rounded-md border border-cf-warning bg-cf-warning-bg px-3 py-2 text-[13px] text-cf-warning">
              No live cluster is connected, so no workers are running. Jobs submitted
              now fail honestly with <span className="font-mono">kubernetes_unavailable</span> —
              worker pods only exist once a cluster is available.
            </p>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Recent worker tasks</CardTitle>
        </CardHeader>
        {jobsQuery.isLoading || tasksQuery.isLoading ? (
          <div className="space-y-2 px-4 py-4">
            <Skeleton className="h-9 w-full" />
            <Skeleton className="h-9 w-full" />
          </div>
        ) : jobsQuery.isError ? (
          <div className="px-4 py-4">
            <ErrorPanel
              message="Could not load jobs."
              onRetry={() => void jobsQuery.refetch()}
            />
          </div>
        ) : rows.length === 0 ? (
          <p className="px-4 py-6 text-[13px] text-cf-text-muted">
            No worker tasks yet. Submit a job and its partitions appear here as
            Kubernetes Jobs.
          </p>
        ) : (
          <div className="divide-y divide-cf-border">
            {rows.map(({ task, job }) => (
              <div
                key={task.id}
                className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5 text-[13px]"
              >
                <div className="flex items-center gap-3">
                  <span className="font-mono text-xs text-cf-text-muted">
                    task-{task.partition_index}
                  </span>
                  <TaskStatusBadge status={task.status} />
                  <Link
                    href={`/jobs/${job.id}`}
                    className="text-cf-accent hover:underline"
                  >
                    {job.name}
                  </Link>
                </div>
                <div className="flex items-center gap-4 font-mono text-xs text-cf-text-muted">
                  <span>{task.samples.toLocaleString()} samples</span>
                  <span>seed {task.seed}</span>
                  <span>attempt {task.attempt}</span>
                  {task.k8s_job_name ? (
                    <span>{task.k8s_job_name}</span>
                  ) : (
                    <span className="text-cf-text-faint">no k8s job yet</span>
                  )}
                  {task.pod_name && <span>{task.pod_name}</span>}
                </div>
              </div>
            ))}
          </div>
        )}
      </Card>
    </div>
  );
}
