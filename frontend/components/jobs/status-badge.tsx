import Badge from "@/components/ui/badge";
import type { JobStatus, TaskStatus } from "@/types/job";

const JOB_TONE: Record<JobStatus, "success" | "running" | "queued" | "warning" | "error" | "neutral"> = {
  CREATED: "queued",
  QUEUED: "queued",
  SCHEDULING: "running",
  RUNNING: "running",
  AGGREGATING: "running",
  COMPLETED: "success",
  FAILED: "error",
  CANCELLING: "warning",
  CANCELLED: "neutral",
  TIMED_OUT: "error",
};

const TASK_TONE: Record<TaskStatus, "success" | "running" | "queued" | "warning" | "error" | "neutral"> = {
  PENDING: "queued",
  SUBMITTED: "queued",
  RUNNING: "running",
  SUCCEEDED: "success",
  FAILED: "error",
  RETRYING: "warning",
  CANCELLED: "neutral",
};

export function JobStatusBadge({ status }: { status: JobStatus }) {
  return <Badge tone={JOB_TONE[status]}>{status}</Badge>;
}

export function TaskStatusBadge({ status }: { status: TaskStatus }) {
  return <Badge tone={TASK_TONE[status]}>{status}</Badge>;
}
