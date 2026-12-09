//! Shared contracts between Django, Rust, C#, C++, and TypeScript.
//!
//! These serde types mirror the JSON schemas in `shared-contracts/`:
//! - `jobs/job-request.schema.json` — the JOB_SUBMITTED payload
//! - `events/lifecycle-event.schema.json` — the versioned event envelope
//! - `results/task-result.schema.json` — the C++ worker RESULT record
//!
//! Every service validates at its boundary. The orchestrator re-validates
//! job requests Django already validated: a message that fails validation
//! here is rejected (and its job failed) rather than trusted.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Limits from `shared-contracts/jobs/job-request.schema.json`.
pub const MAX_SAMPLES: u64 = 1_000_000_000;
pub const MAX_WORKERS: usize = 16;
pub const MAX_THREADS_PER_WORKER: u32 = 16;
pub const MAX_CPU_REQUEST_MILLICORES: u32 = 8_000;
pub const MAX_CPU_LIMIT_MILLICORES: u32 = 16_000;
pub const MAX_MEMORY_REQUEST_MIB: u32 = 8_192;
pub const MAX_MEMORY_LIMIT_MIB: u32 = 16_384;
pub const MAX_RETRIES: u32 = 5;
pub const MAX_TIMEOUT_SECONDS: u64 = 3_600;
/// Reference value of Pi used for absolute-error reporting.
pub const REFERENCE_PI: f64 = 3.141592653589793;

/// Execution configuration of a submitted job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionConfig {
    pub mode: String,
    pub workers: usize,
    pub threads_per_worker: u32,
    #[serde(default)]
    pub cpu_request_millicores: Option<u32>,
    #[serde(default)]
    pub cpu_limit_millicores: Option<u32>,
    #[serde(default)]
    pub memory_request_mib: Option<u32>,
    #[serde(default)]
    pub memory_limit_mib: Option<u32>,
    #[serde(default)]
    pub max_retries: Option<u32>,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

/// One task as partitioned by Django (authoritative task list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobTaskSpec {
    pub task_id: Uuid,
    pub partition_index: usize,
    pub samples: u64,
    pub seed: u64,
}

/// Payload of a JOB_SUBMITTED command, exactly as Django publishes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRequest {
    pub name: String,
    pub algorithm: String,
    pub parameters: JobParameters,
    pub execution: ExecutionConfig,
    pub tasks: Vec<JobTaskSpec>,
}

/// Algorithm parameters of a job request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobParameters {
    pub samples: u64,
    pub seed: u64,
}

impl JobRequest {
    /// Validate the request against the shared job-request schema limits.
    /// Returns the first problem found, as a human-readable reason.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.len() > 128 {
            return Err("name must be 1-128 characters".to_string());
        }
        if self.algorithm != "MONTE_CARLO_PI" {
            return Err(format!("unsupported algorithm: {}", self.algorithm));
        }
        if self.parameters.samples < 1 || self.parameters.samples > MAX_SAMPLES {
            return Err(format!(
                "samples must be between 1 and {MAX_SAMPLES}"
            ));
        }
        let ex = &self.execution;
        if !matches!(ex.mode.as_str(), "SEQUENTIAL" | "MULTITHREADED" | "DISTRIBUTED") {
            return Err(format!("unsupported mode: {}", ex.mode));
        }
        if ex.workers < 1 || ex.workers > MAX_WORKERS {
            return Err(format!("workers must be between 1 and {MAX_WORKERS}"));
        }
        if ex.mode == "SEQUENTIAL" && (ex.workers != 1 || ex.threads_per_worker != 1) {
            return Err("SEQUENTIAL mode requires workers = 1 and threadsPerWorker = 1".to_string());
        }
        if ex.threads_per_worker < 1 || ex.threads_per_worker > MAX_THREADS_PER_WORKER {
            return Err(format!(
                "threadsPerWorker must be between 1 and {MAX_THREADS_PER_WORKER}"
            ));
        }
        if let Some(v) = ex.cpu_request_millicores {
            if !(10..=MAX_CPU_REQUEST_MILLICORES).contains(&v) {
                return Err(format!(
                    "cpuRequestMillicores must be between 10 and {MAX_CPU_REQUEST_MILLICORES}"
                ));
            }
        }
        if let Some(v) = ex.cpu_limit_millicores {
            if !(10..=MAX_CPU_LIMIT_MILLICORES).contains(&v) {
                return Err(format!(
                    "cpuLimitMillicores must be between 10 and {MAX_CPU_LIMIT_MILLICORES}"
                ));
            }
        }
        if let (Some(req), Some(lim)) = (ex.cpu_request_millicores, ex.cpu_limit_millicores) {
            if lim < req {
                return Err("cpuLimitMillicores must be >= cpuRequestMillicores".to_string());
            }
        }
        if let Some(v) = ex.memory_request_mib {
            if !(16..=MAX_MEMORY_REQUEST_MIB).contains(&v) {
                return Err(format!(
                    "memoryRequestMiB must be between 16 and {MAX_MEMORY_REQUEST_MIB}"
                ));
            }
        }
        if let Some(v) = ex.memory_limit_mib {
            if !(16..=MAX_MEMORY_LIMIT_MIB).contains(&v) {
                return Err(format!(
                    "memoryLimitMiB must be between 16 and {MAX_MEMORY_LIMIT_MIB}"
                ));
            }
        }
        if let (Some(req), Some(lim)) = (ex.memory_request_mib, ex.memory_limit_mib) {
            if lim < req {
                return Err("memoryLimitMiB must be >= memoryRequestMiB".to_string());
            }
        }
        if let Some(v) = ex.max_retries {
            if v > MAX_RETRIES {
                return Err(format!("maxRetries must be at most {MAX_RETRIES}"));
            }
        }
        if let Some(v) = ex.timeout_seconds {
            if !(10..=MAX_TIMEOUT_SECONDS).contains(&v) {
                return Err(format!(
                    "timeoutSeconds must be between 10 and {MAX_TIMEOUT_SECONDS}"
                ));
            }
        }
        // The published task list must cover the requested samples exactly.
        let listed: u64 = self.tasks.iter().map(|t| t.samples).sum();
        if listed != self.parameters.samples {
            return Err(format!(
                "task list samples ({listed}) do not match requested samples ({})",
                self.parameters.samples
            ));
        }
        let expected_workers = if ex.mode == "DISTRIBUTED" { ex.workers } else { 1 };
        if self.tasks.len() != expected_workers {
            return Err(format!(
                "task list has {} tasks, expected {expected_workers} for mode {}",
                self.tasks.len(),
                ex.mode
            ));
        }
        // Partition indices must be in order.
        for (i, task) in self.tasks.iter().enumerate() {
            if task.partition_index != i {
                return Err(format!(
                    "task at position {i} has partition_index {}, expected {i}",
                    task.partition_index
                ));
            }
        }
        // Cross-check Django's published task list against this
        // service's own partitioning rule: the two must agree exactly.
        // (partition_samples is the same rule Django implements in
        // api-gateway/apps/jobs/partitioning.py.)
        let expected = crate::partitioning::partition_samples(self.parameters.samples, expected_workers)
            .map_err(|e| format!("partitioning failed: {e}"))?;
        for (i, task) in self.tasks.iter().enumerate() {
            if task.samples != expected[i] {
                return Err(format!(
                    "task {i} samples {} do not match partitioned value {}",
                    task.samples, expected[i]
                ));
            }
            if task.seed != crate::partitioning::partition_seed(self.parameters.seed, i) {
                return Err(format!(
                    "task {i} seed {} does not match base seed {} + {i}",
                    task.seed, self.parameters.seed
                ));
            }
        }
        Ok(())
    }

    /// CPU request in millicores (schema default when Django omits it).
    pub fn cpu_request_millicores(&self) -> u32 {
        self.execution.cpu_request_millicores.unwrap_or(250)
    }

    /// CPU limit in millicores.
    pub fn cpu_limit_millicores(&self) -> u32 {
        self.execution.cpu_limit_millicores.unwrap_or(1000)
    }

    /// Memory request in MiB.
    pub fn memory_request_mib(&self) -> u32 {
        self.execution.memory_request_mib.unwrap_or(64)
    }

    /// Memory limit in MiB.
    pub fn memory_limit_mib(&self) -> u32 {
        self.execution.memory_limit_mib.unwrap_or(256)
    }

    /// Maximum pod retries for a task (Kubernetes Job backoffLimit).
    pub fn max_retries(&self) -> u32 {
        self.execution.max_retries.unwrap_or(2)
    }

    /// Per-task execution deadline in seconds (Kubernetes activeDeadlineSeconds).
    pub fn timeout_seconds(&self) -> u64 {
        self.execution.timeout_seconds.unwrap_or(300)
    }
}

/// Versioned lifecycle event envelope (shared-contracts/events).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifecycleEvent {
    pub schema_version: u32,
    pub event_id: Uuid,
    pub event_type: String,
    pub job_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence: Option<u64>,
    pub timestamp: DateTime<Utc>,
    pub source: String,
    pub payload: serde_json::Value,
}

impl LifecycleEvent {
    /// Build a new event. `sequence` is the orchestrator's per-job
    /// monotonic counter; Django stores it as given.
    pub fn new(
        event_type: &str,
        job_id: Uuid,
        task_id: Option<Uuid>,
        attempt: Option<u32>,
        sequence: u64,
        payload: serde_json::Value,
    ) -> Self {
        Self {
            schema_version: 1,
            event_id: Uuid::new_v4(),
            event_type: event_type.to_string(),
            job_id,
            task_id,
            attempt,
            sequence: Some(sequence),
            timestamp: Utc::now(),
            source: "orchestrator".to_string(),
            payload,
        }
    }
}

/// One newline-delimited JSON record from a C++ worker's stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WorkerLogLine {
    #[serde(rename = "CONFIG")]
    Config {
        #[serde(rename = "jobId")]
        job_id: Uuid,
        #[serde(rename = "taskId")]
        task_id: Uuid,
        samples: u64,
        seed: u64,
        #[serde(rename = "partitionIndex")]
        partition_index: usize,
        threads: u32,
        mode: String,
    },
    #[serde(rename = "PROGRESS")]
    Progress {
        #[serde(rename = "jobId")]
        job_id: Uuid,
        #[serde(rename = "taskId")]
        task_id: Uuid,
        #[serde(rename = "completedSamples")]
        completed_samples: u64,
        #[serde(rename = "totalSamples")]
        total_samples: u64,
    },
    #[serde(rename = "RESULT")]
    Result(WorkerResult),
}

/// The final numerical result of one task (shared-contracts/results).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerResult {
    pub job_id: Uuid,
    pub task_id: Uuid,
    pub samples: u64,
    pub hits: u64,
    pub estimated_pi: f64,
    pub absolute_error: f64,
    pub compute_duration_ms: u64,
    pub mode: String,
    pub worker_id: String,
}

impl WorkerResult {
    /// Validate a RESULT record against the task it claims to be for.
    /// A record that fails validation is never aggregated.
    pub fn validate_for(&self, job_id: Uuid, task: &JobTaskSpec) -> Result<(), String> {
        if self.job_id != job_id {
            return Err(format!(
                "RESULT jobId {} does not match job {}",
                self.job_id, job_id
            ));
        }
        if self.task_id != task.task_id {
            return Err(format!(
                "RESULT taskId {} does not match task {}",
                self.task_id, task.task_id
            ));
        }
        if self.samples != task.samples {
            return Err(format!(
                "RESULT samples {} do not match task samples {}",
                self.samples, task.samples
            ));
        }
        if self.hits > self.samples {
            return Err(format!(
                "RESULT hits {} exceed samples {}",
                self.hits, self.samples
            ));
        }
        if !(0.0..=4.0).contains(&self.estimated_pi) {
            return Err(format!(
                "RESULT estimatedPi {} out of range [0, 4]",
                self.estimated_pi
            ));
        }
        if self.absolute_error < 0.0 {
            return Err("RESULT absoluteError must be >= 0".to_string());
        }
        // Cross-check the estimate against the raw counts: the worker must
        // not report an estimate inconsistent with its own hits/samples.
        if self.samples > 0 {
            let expected = 4.0 * self.hits as f64 / self.samples as f64;
            if (expected - self.estimated_pi).abs() > 1e-9 {
                return Err(format!(
                    "RESULT estimatedPi {} inconsistent with hits/samples (expected {expected})",
                    self.estimated_pi
                ));
            }
        }
        Ok(())
    }
}

/// Parse one worker stdout line. Returns `None` for blank lines;
/// anything else that fails to parse is an error (malformed output is a
/// failure reason, never silently ignored).
pub fn parse_worker_line(line: &str) -> Result<Option<WorkerLogLine>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<WorkerLogLine>(trimmed)
        .map(Some)
        .map_err(|e| format!("malformed worker log line: {e}: {trimmed}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid_request() -> JobRequest {
        serde_json::from_value(json!({
            "name": "Monte Carlo Pi Estimation",
            "algorithm": "MONTE_CARLO_PI",
            "parameters": {"samples": 10_000_003, "seed": 42},
            "execution": {
                "mode": "DISTRIBUTED", "workers": 4, "threadsPerWorker": 2,
                "cpuRequestMillicores": 250, "cpuLimitMillicores": 1000,
                "memoryRequestMiB": 64, "memoryLimitMiB": 256,
                "maxRetries": 2, "timeoutSeconds": 300
            },
            "tasks": [
                {"taskId": "11111111-1111-4111-8111-111111111111", "partitionIndex": 0, "samples": 2500001, "seed": 42},
                {"taskId": "22222222-2222-4222-8222-222222222222", "partitionIndex": 1, "samples": 2500001, "seed": 43},
                {"taskId": "33333333-3333-4333-8333-333333333333", "partitionIndex": 2, "samples": 2500001, "seed": 44},
                {"taskId": "44444444-4444-4444-8444-444444444444", "partitionIndex": 3, "samples": 2500000, "seed": 45}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn valid_request_passes_validation() {
        assert!(valid_request().validate().is_ok());
    }

    #[test]
    fn validation_rejects_bad_algorithm_and_limits() {
        let mut req = valid_request();
        req.algorithm = "MANDELBROT".to_string();
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.parameters.samples = 0;
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.parameters.samples = MAX_SAMPLES + 1;
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.execution.workers = 0;
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.execution.workers = MAX_WORKERS + 1;
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.execution.threads_per_worker = MAX_THREADS_PER_WORKER + 1;
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.execution.cpu_request_millicores = Some(1000);
        req.execution.cpu_limit_millicores = Some(500);
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.execution.max_retries = Some(MAX_RETRIES + 1);
        assert!(req.validate().is_err());

        let mut req = valid_request();
        req.execution.timeout_seconds = Some(5);
        assert!(req.validate().is_err());
    }

    #[test]
    fn validation_rejects_task_list_mismatch() {
        // Task samples must sum to the requested total.
        let mut req = valid_request();
        req.tasks[0].samples = 1;
        assert!(req.validate().is_err());

        // Seeds must be base + partition index.
        let mut req = valid_request();
        req.tasks[2].seed = 99;
        assert!(req.validate().is_err());

        // Partition indices must be in order.
        let mut req = valid_request();
        req.tasks[1].partition_index = 7;
        assert!(req.validate().is_err());

        // Sequential mode has exactly one task.
        let mut req = valid_request();
        req.execution.mode = "SEQUENTIAL".to_string();
        req.execution.workers = 1;
        req.execution.threads_per_worker = 1;
        assert!(req.validate().is_err());
    }

    #[test]
    fn validation_rejects_sequential_with_many_workers() {
        let mut req = valid_request();
        req.execution.mode = "SEQUENTIAL".to_string();
        assert!(req.validate().is_err());
    }

    #[test]
    fn validation_agrees_with_django_partitioning() {
        // Django's rule (api-gateway/apps/jobs/partitioning.py): the
        // remainder goes one sample each to the earliest partitions.
        // 1 sample / 4 workers -> [1, 0, 0, 0] — zero-sample partitions
        // are legal and must validate here.
        let req: JobRequest = serde_json::from_value(json!({
            "name": "tiny", "algorithm": "MONTE_CARLO_PI",
            "parameters": {"samples": 1, "seed": 7},
            "execution": {"mode": "DISTRIBUTED", "workers": 4, "threadsPerWorker": 1},
            "tasks": [
                {"taskId": "11111111-1111-4111-8111-111111111111", "partitionIndex": 0, "samples": 1, "seed": 7},
                {"taskId": "22222222-2222-4222-8222-222222222222", "partitionIndex": 1, "samples": 0, "seed": 8},
                {"taskId": "33333333-3333-4333-8333-333333333333", "partitionIndex": 2, "samples": 0, "seed": 9},
                {"taskId": "44444444-4444-4444-8444-444444444444", "partitionIndex": 3, "samples": 0, "seed": 10}
            ]
        }))
        .unwrap();
        assert!(req.validate().is_ok());

        // A task list that disagrees with the rule is rejected, even
        // when its samples still sum to the total.
        let mut req2 = req.clone();
        req2.tasks[0].samples = 0;
        req2.tasks[1].samples = 1;
        assert!(req2.validate().is_err());
    }

    #[test]
    fn worker_result_validation() {
        let task = JobTaskSpec {
            task_id: Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap(),
            partition_index: 0,
            samples: 1_000_000,
            seed: 42,
        };
        let job_id = Uuid::parse_str("99999999-9999-4999-8999-999999999999").unwrap();
        let good = WorkerResult {
            job_id,
            task_id: task.task_id,
            samples: 1_000_000,
            hits: 785_398,
            estimated_pi: 4.0 * 785_398.0 / 1_000_000.0,
            absolute_error: 0.0,
            compute_duration_ms: 125,
            mode: "DISTRIBUTED".to_string(),
            worker_id: "w-1".to_string(),
        };
        assert!(good.validate_for(job_id, &task).is_ok());

        let mut bad = good.clone();
        bad.hits = 1_000_001;
        bad.estimated_pi = 4.0 * bad.hits as f64 / bad.samples as f64;
        assert!(bad.validate_for(job_id, &task).is_err());

        let mut bad = good.clone();
        bad.estimated_pi = 3.0; // inconsistent with hits/samples
        assert!(bad.validate_for(job_id, &task).is_err());

        let mut bad = good.clone();
        bad.samples = 999_999;
        assert!(bad.validate_for(job_id, &task).is_err());
    }

    #[test]
    fn worker_line_parsing() {
        let line = r#"{"type":"RESULT","jobId":"99999999-9999-4999-8999-999999999999","taskId":"11111111-1111-4111-8111-111111111111","samples":1000000,"hits":785398,"estimatedPi":3.141592,"absoluteError":0.0,"computeDurationMs":125,"mode":"DISTRIBUTED","workerId":"w-1"}"#;
        let parsed = parse_worker_line(line).unwrap().unwrap();
        assert!(matches!(parsed, WorkerLogLine::Result(_)));

        let line = r#"{"type":"PROGRESS","jobId":"99999999-9999-4999-8999-999999999999","taskId":"11111111-1111-4111-8111-111111111111","completedSamples":500000,"totalSamples":1000000}"#;
        let parsed = parse_worker_line(line).unwrap().unwrap();
        assert!(matches!(parsed, WorkerLogLine::Progress { .. }));

        assert!(parse_worker_line("").unwrap().is_none());
        assert!(parse_worker_line("not json").is_err());
        assert!(parse_worker_line(r#"{"type":"BOGUS"}"#).is_err());
    }
}
