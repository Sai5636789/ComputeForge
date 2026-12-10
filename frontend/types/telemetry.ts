// Telemetry shapes returned by the C# telemetry service
// (GET /api/v1/telemetry/...). Progress is a 0–100 percentage computed
// from real sample counts; measured CPU/memory are null when the
// cluster cannot report them — never invented.

export interface TelemetryTask {
  taskId: string;
  partitionIndex: number;
  status: string;
  samples: number;
  completedSamples: number;
  attempt: number;
  startedAt: string | null;
  completedAt: string | null;
  errorMessage: string | null;
  k8sJobName: string | null;
  podName: string | null;
  computeDurationMs: number | null;
  estimatedPi: number | null;
  hits: number | null;
}

export interface TelemetryResult {
  estimatedPi: number;
  absoluteError: number;
  totalSamples: number;
  totalHits: number;
  workers: number;
  threadsPerWorker: number;
  computeDurationMs: number;
  endToEndDurationMs: number;
  taskResults: Array<Record<string, unknown>>;
}

export interface TelemetryJob {
  jobId: string;
  name: string | null;
  algorithm: string | null;
  status: string;
  progress: number;
  completedSamples: number;
  totalSamples: number;
  completedTasks: number;
  runningTasks: number;
  failedTasks: number;
  totalTasks: number;
  retryCount: number;
  failureCount: number;
  startedAt: string | null;
  completedAt: string | null;
  updatedAt: string;
  elapsedMs: number | null;
  throughputSamplesPerSec: number | null;
  failureReason: string | null;
  seededFromDjango: boolean;
  tasks: TelemetryTask[];
  result: TelemetryResult | null;
}

export interface TelemetryEvent {
  eventId: string;
  eventType: string;
  jobId: string;
  taskId: string | null;
  attempt: number | null;
  sequence: number | null;
  timestamp: string;
  source: string;
  payload: Record<string, unknown>;
}

export interface TelemetryAlert {
  id: string;
  jobId: string;
  taskId: string | null;
  type: string;
  severity: "error" | "warning" | "info";
  message: string;
  createdAt: string;
  sourceEventId: string | null;
}

export interface TelemetrySummary {
  jobId: string;
  status: string;
  progress: number;
  completedSamples: number;
  totalSamples: number;
  completedTasks: number;
  runningTasks: number;
  failedTasks: number;
  totalTasks: number;
  retryCount: number;
  failureCount: number;
  startedAt: string | null;
  completedAt: string | null;
  elapsedMs: number | null;
  throughputSamplesPerSec: number | null;
  measuredCpuMillicores: number | null;
  measuredMemoryMiB: number | null;
  measuredUsageNote: string | null;
  failureReason: string | null;
}

export interface ClusterHealth {
  kubernetes: string;
  reachable: boolean;
  nats: string | null;
  activeJobs: number | null;
  trackedJobs: number | null;
  admissionRunningJobs: number | null;
  admissionQueuedJobs: number | null;
  reason: string | null;
}
