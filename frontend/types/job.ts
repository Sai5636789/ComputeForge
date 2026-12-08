export type JobStatus =
  | "CREATED"
  | "QUEUED"
  | "SCHEDULING"
  | "RUNNING"
  | "AGGREGATING"
  | "COMPLETED"
  | "FAILED"
  | "CANCELLING"
  | "CANCELLED"
  | "TIMED_OUT";

export type TaskStatus =
  | "PENDING"
  | "SUBMITTED"
  | "RUNNING"
  | "SUCCEEDED"
  | "FAILED"
  | "RETRYING"
  | "CANCELLED";

export interface JobExecution {
  mode: "SEQUENTIAL" | "MULTITHREADED" | "DISTRIBUTED";
  workers: number;
  threadsPerWorker: number;
  cpuRequestMillicores: number;
  cpuLimitMillicores: number;
  memoryRequestMiB: number;
  memoryLimitMiB: number;
  maxRetries: number;
  timeoutSeconds: number;
}

export interface JobParameters {
  samples: number;
  seed: number;
  [key: string]: unknown;
}

export interface Job {
  id: string;
  name: string;
  algorithm: string;
  parameters: JobParameters;
  execution: JobExecution;
  status: JobStatus;
  progress: number;
  created_at: string;
  started_at: string | null;
  completed_at: string | null;
  failure_reason: string;
  revision: number;
  result: string | null;
  task_count: number;
}

export interface JobTask {
  id: string;
  job: string;
  partition_index: number;
  samples: number;
  seed: number;
  status: TaskStatus;
  attempt: number;
  k8s_job_name: string;
  pod_name: string;
  started_at: string | null;
  completed_at: string | null;
  error_message: string;
}

export interface JobEvent {
  id: string;
  job: string;
  task: string | null;
  event_id: string;
  event_type: string;
  sequence: number;
  source: string;
  payload: Record<string, unknown>;
  created_at: string;
}

export interface JobResult {
  id: string;
  job: string;
  estimated_pi: number;
  absolute_error: number;
  total_samples: number;
  total_hits: number;
  workers: number;
  threads_per_worker: number;
  compute_duration_ms: number;
  end_to_end_duration_ms: number;
  task_results: Array<Record<string, unknown>>;
  created_at: string;
}

export interface Algorithm {
  id: string;
  name: string;
  description: string;
  available: boolean;
  unavailable_reason: string;
  required_parameters: string[];
  parameter_schema: Record<string, unknown>;
  modes: string[];
}

export interface DashboardStats {
  total_jobs: number;
  running_jobs: number;
  queued_jobs: number;
  completed_jobs: number;
  failed_jobs: number;
}

export interface User {
  id: string;
  email: string;
  name: string;
}
