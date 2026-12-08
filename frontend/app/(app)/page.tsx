"use client";

import { useQuery } from "@tanstack/react-query";
import Link from "next/link";
import { useRouter } from "next/navigation";

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import ErrorPanel from "@/components/ui/error-panel";
import JobTable from "@/components/jobs/job-table";
import Skeleton from "@/components/ui/skeleton";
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

  const stats = statsQuery.data;
  const recentJobs = jobsQuery.data?.results ?? [];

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
              Live cluster metrics arrive with the orchestrator milestone
            </span>
          </div>
        </CardHeader>
        <CardContent>
          <div className="grid grid-cols-3 gap-4 text-[13px]">
            <div>
              <p className="text-xs text-cf-text-muted">Total jobs</p>
              <p className="tnum mt-1 font-mono text-lg">
                {statsQuery.isLoading ? "—" : (stats?.total_jobs ?? 0)}
              </p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Running now</p>
              <p className="tnum mt-1 font-mono text-lg">
                {statsQuery.isLoading ? "—" : (stats?.running_jobs ?? 0)}
              </p>
            </div>
            <div>
              <p className="text-xs text-cf-text-muted">Queued</p>
              <p className="tnum mt-1 font-mono text-lg">
                {statsQuery.isLoading ? "—" : (stats?.queued_jobs ?? 0)}
              </p>
            </div>
          </div>
        </CardContent>
      </Card>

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
