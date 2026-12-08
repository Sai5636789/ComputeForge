"use client";

import { useQuery } from "@tanstack/react-query";
import Link from "next/link";
import { useSearchParams } from "next/navigation";
import { Suspense, useState } from "react";

import JobTable from "@/components/jobs/job-table";
import { Card } from "@/components/ui/card";
import ErrorPanel from "@/components/ui/error-panel";
import Input from "@/components/ui/input";
import Select from "@/components/ui/select";
import Skeleton from "@/components/ui/skeleton";
import { apiFetch } from "@/lib/api";
import type { Job } from "@/types/job";

const STATUS_OPTIONS = [
  { value: "", label: "All statuses" },
  { value: "CREATED", label: "Created" },
  { value: "QUEUED", label: "Queued" },
  { value: "SCHEDULING", label: "Scheduling" },
  { value: "RUNNING", label: "Running" },
  { value: "AGGREGATING", label: "Aggregating" },
  { value: "COMPLETED", label: "Completed" },
  { value: "FAILED", label: "Failed" },
  { value: "CANCELLED", label: "Cancelled" },
  { value: "TIMED_OUT", label: "Timed out" },
];

export default function JobsPage() {
  return (
    <Suspense fallback={<Skeleton className="h-64 w-full" />}>
      <JobsContent />
    </Suspense>
  );
}

function JobsContent() {
  const searchParams = useSearchParams();
  const [status, setStatus] = useState(searchParams.get("status") ?? "");
  const [search, setSearch] = useState("");

  const jobsQuery = useQuery({
    queryKey: ["jobs", status, search],
    queryFn: () => {
      const params = new URLSearchParams();
      if (status) params.set("status", status);
      if (search) params.set("search", search);
      const qs = params.toString();
      return apiFetch<{ results: Job[]; count: number }>(`/api/v1/jobs${qs ? `?${qs}` : ""}`);
    },
  });

  const jobs = jobsQuery.data?.results ?? [];

  return (
    <div className="space-y-6">
      <div className="flex items-end justify-between">
        <div>
          <h1 className="text-xl font-semibold">Jobs</h1>
          <p className="mt-1 text-[13px] text-cf-text-muted">
            Every job you have submitted, with its current state.
          </p>
        </div>
        <Link
          href="/jobs/new"
          className="inline-flex items-center rounded-md bg-cf-accent px-3 py-1.5 text-[13px] font-medium text-white hover:bg-cf-accent-hover"
        >
          New Job
        </Link>
      </div>

      <div className="flex flex-wrap items-center gap-3">
        <Select
          value={status}
          onChange={(e) => setStatus(e.target.value)}
          className="w-44"
          aria-label="Filter by status"
        >
          {STATUS_OPTIONS.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </Select>
        <Input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder="Search by name…"
          className="w-64"
          aria-label="Search jobs by name"
        />
        {jobsQuery.data && (
          <span className="text-[13px] text-cf-text-muted">
            {jobsQuery.data.count} {jobsQuery.data.count === 1 ? "job" : "jobs"}
          </span>
        )}
      </div>

      <Card>
        {jobsQuery.isLoading ? (
          <div className="space-y-2 px-4 py-4">
            <Skeleton className="h-9 w-full" />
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
        ) : (
          <JobTable jobs={jobs} />
        )}
      </Card>
    </div>
  );
}
