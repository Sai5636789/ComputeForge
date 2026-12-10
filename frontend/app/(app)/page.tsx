"use client";

import { useQuery } from "@tanstack/react-query";
import Link from "next/link";
import { useRouter } from "next/navigation";

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import ErrorPanel from "@/components/ui/error-panel";
import JobTable from "@/components/jobs/job-table";
import Skeleton from "@/components/ui/skeleton";
import { getClusterHealth, getTelemetryAlerts } from "@/lib/telemetry";
import { apiFetch } from "@/lib/api";
import type { DashboardStats, Job, JobStatus } from "@/types/job";

const COUNTERS: Array<{ label: string; status: JobStatus | null; tone: string }> = [
  { label: "RUNNING", status: "RUNNING", tone: "text-cf-running" },
  { label: "QUEUED", status: "QUEUED", tone: "text-cf-queued" },
  { label: "SUCCEEDED", status: "COMPLETED", tone: "text-cf-success" },
  { label: "FAILED", status: "FAILED", tone: "text-cf-error" },
];

export default function OverviewPage() {
  const router = useRouter();
  const statsQuery = useQuery({
    queryKey: ["dashboard-stats"],
    queryFn: () => apiFetch<DashboardStats>("/api/v1/jobs/dashboard/stats"),
  });
  const jobsQuery = useQuery({
    queryKey: ["jobs-recent"],
    queryFn: () => apiFetch<{ results: Job[] }>("/api/v1/jobs?page_size=5"),
  });
  const clusterQuery = useQuery({
    queryKey: ["cluster-health"],
    queryFn: getClusterHealth,
    refetchInterval: 15000,
    retry: false,
  });
  const alertsQuery = useQuery({
    queryKey: ["telemetry-alerts"],
    queryFn: () => getTelemetryAlerts(),
    refetchInterval: 15000,
    retry: false,
  });

  const stats = statsQuery.data;
  const recentJobs = jobsQuery.data?.results ?? [];
  const cluster = clusterQuery.data;
  const alerts = (alertsQuery.data ?? []).slice(0, 3);

  const goToJobs = (status: JobStatus | null) => {
    router.push(status ? `/jobs?status=${status}` : "/jobs");
  };

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-semibold">Overview</h1>
        <p className="mt-1 text-[13px] text-cf-text-muted">
          Job state across your workspace, live from the control plane.
        </p>
      </div>

      {statsQuery.isError ? (
        <ErrorPanel
          message="Could not load dashboard statistics. The API may be unreachable."
          onRetry={() => void statsQuery.refetch()}
        />
      ) : (
        <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
          {COUNTERS.map((c) => (
            <button
              key={c.label}
              onClick={() => goToJobs(c.status)}
              className="rounded-lg border border-cf-border bg-cf-surface px-4 py-4 text-left transition-colors hover:border-cf-border-strong hover:bg-cf-surface-hover"
            >
              <p className={`text-xs font-medium tracking-wide ${c.tone}`}>{c.label}</p>
              <p className="tnum mt-1 text-2xl font-semibold">
                {statsQuery.isLoading ? (
                  <Skeleton className="h-7 w-12" />
                ) : (
                  (stats?.[c.status === "COMPLETED" ? "completed_jobs" : c.status === "FAILED" ? "failed_jobs" : c.status === "RUNNING" ? "running_jobs" : "queued_jobs"] ?? 0)
                )}
              </p>
            </button>
          ))}
        </div>
      )}

      <Card>
        <CardHeader>
          <div className="flex items-center justify-between">
            <CardTitle>Cluster health</CardTitle>
            <span className="text-xs text-cf-text-faint">
              {clusterQuery.isLoading
                ? "Loading…"
                : cluster
                  ? `Kubernetes: ${cluster.kubernetes}`
                  : "Telemetry unreachable"}
            </span>
          </div>
        </CardHeader>
        <CardContent>
          {clusterQuery.isError || !cluster ? (
            <p className="text-[13px] text-cf-text-muted">
              Cluster state is unavailable — the telemetry service is not reachable. Job
              data above still comes from the control plane.
            </p>
          ) : (
            <div className="grid grid-cols-3 gap-4 text-[13px] sm:grid-cols-4">
              <div>
                <p className="text-xs text-cf-text-muted">Kubernetes</p>
                <p className="tnum mt-1 font-mono text-lg capitalize">{cluster.kubernetes}</p>
                {cluster.reason && (
                  <p className="mt-1 text-xs text-cf-text-faint">{cluster.reason}</p>
                )}
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">NATS JetStream</p>
                <p className="tnum mt-1 font-mono text-lg">{cluster.nats ?? "—"}</p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Active jobs</p>
                <p className="tnum mt-1 font-mono text-lg">{cluster.activeJobs ?? "—"}</p>
              </div>
              <div>
                <p className="text-xs text-cf-text-muted">Queued (admission)</p>
                <p className="tnum mt-1 font-mono text-lg">{cluster.admissionQueuedJobs ?? "—"}</p>
              </div>
            </div>
          )}
          <p className="mt-3 text-xs text-cf-text-faint">
            Resource usage is shown per job from its requests and limits; live CPU/memory
            measurement needs a cluster metrics source and is not invented here.
          </p>
        </CardContent>
      </Card>

      {alerts.length > 0 && (
        <Card>
          <CardHeader>
            <div className="flex items-center justify-between">
              <CardTitle>Recent alerts</CardTitle>
              <Link href="/alerts" className="text-[13px] text-cf-accent hover:underline">
                View all
              </Link>
            </div>
          </CardHeader>
          <div className="divide-y divide-cf-border">
            {alerts.map((alert) => (
              <Link
                key={alert.id}
                href={`/jobs/${alert.jobId}`}
                className="block px-4 py-2.5 text-[13px] hover:bg-cf-surface-hover"
              >
                <span
                  className={`font-medium ${
                    alert.severity === "error" ? "text-cf-error" : "text-cf-warning"
                  }`}
                >
                  {alert.type}
                </span>
                <span className="text-cf-text-muted"> — {alert.message}</span>
                <span className="ml-2 font-mono text-xs text-cf-text-faint">
                  {new Date(alert.createdAt).toLocaleTimeString()}
                </span>
              </Link>
            ))}
          </div>
        </Card>
      )}

      <Card>
        <CardHeader>
          <div className="flex items-center justify-between">
            <CardTitle>Recent jobs</CardTitle>
            <Link href="/jobs" className="text-[13px] text-cf-accent hover:underline">
              View all
            </Link>
          </div>
        </CardHeader>
        {jobsQuery.isLoading ? (
          <div className="space-y-2 px-4 py-4">
            <Skeleton className="h-9 w-full" />
            <Skeleton className="h-9 w-full" />
            <Skeleton className="h-9 w-full" />
          </div>
        ) : jobsQuery.isError ? (
          <div className="px-4 py-4">
            <ErrorPanel
              message="Could not load recent jobs."
              onRetry={() => void jobsQuery.refetch()}
            />
          </div>
        ) : (
          <JobTable jobs={recentJobs} />
        )}
      </Card>
    </div>
  );
}
