import Link from "next/link";

import ProgressBar from "@/components/ui/progress";
import { JobStatusBadge } from "@/components/jobs/status-badge";
import type { Job } from "@/types/job";

function formatRelative(iso: string): string {
  const diff = Date.now() - new Date(iso).getTime();
  const minutes = Math.floor(diff / 60000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  return `${Math.floor(hours / 24)}d ago`;
}

export default function JobTable({ jobs }: { jobs: Job[] }) {
  if (jobs.length === 0) {
    return (
      <div className="flex flex-col items-center justify-center px-4 py-16 text-center">
        <p className="text-sm font-medium text-cf-text">No jobs yet</p>
        <p className="mt-1 max-w-sm text-[13px] text-cf-text-muted">
          Submit your first computational job and it will appear here with its live
          status, tasks, and results.
        </p>
        <Link
          href="/jobs/new"
          className="mt-4 inline-flex items-center rounded-md bg-cf-accent px-3 py-1.5 text-[13px] font-medium text-white hover:bg-cf-accent-hover"
        >
          New Job
        </Link>
      </div>
    );
  }

  return (
    <div className="overflow-x-auto">
      <table className="w-full text-left text-[13px]">
        <thead>
          <tr className="border-b border-cf-border text-xs text-cf-text-muted">
            <th className="px-4 py-2.5 font-medium">Job</th>
            <th className="px-4 py-2.5 font-medium">Algorithm</th>
            <th className="px-4 py-2.5 font-medium">Status</th>
            <th className="px-4 py-2.5 font-medium">Progress</th>
            <th className="px-4 py-2.5 text-right font-medium">Samples</th>
            <th className="px-4 py-2.5 text-right font-medium">Created</th>
          </tr>
        </thead>
        <tbody>
          {jobs.map((job) => (
            <tr key={job.id} className="border-b border-cf-border last:border-0 hover:bg-cf-surface-hover">
              <td className="px-4 py-2.5">
                <Link href={`/jobs/${job.id}`} className="font-medium text-cf-text hover:text-cf-accent">
                  {job.name}
                </Link>
                <div className="font-mono text-xs text-cf-text-faint">{job.id.slice(0, 8)}</div>
              </td>
              <td className="px-4 py-2.5 text-cf-text-secondary">{job.algorithm}</td>
              <td className="px-4 py-2.5">
                <JobStatusBadge status={job.status} />
              </td>
              <td className="px-4 py-2.5">
                <div className="flex items-center gap-2">
                  <ProgressBar value={job.progress} className="w-24" />
                  <span className="tnum font-mono text-xs text-cf-text-secondary">
                    {job.progress.toFixed(0)}%
                  </span>
                </div>
              </td>
              <td className="tnum px-4 py-2.5 text-right font-mono text-cf-text-secondary">
                {job.parameters.samples.toLocaleString()}
              </td>
              <td className="px-4 py-2.5 text-right text-cf-text-muted">
                {formatRelative(job.created_at)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
