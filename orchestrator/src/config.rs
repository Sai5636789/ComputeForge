//! Orchestrator configuration from environment variables.

use crate::admission::AdmissionLimits;

/// Runtime configuration for the orchestrator.
#[derive(Debug, Clone)]
pub struct Config {
    /// NATS server URL, e.g. `nats://127.0.0.1:4222`.
    pub nats_url: String,
    /// JetStream stream holding job commands.
    pub jobs_stream: String,
    /// JetStream stream for lifecycle events.
    pub events_stream: String,
    /// Kubernetes namespace worker Jobs are created in.
    pub worker_namespace: String,
    /// Container image for C++ worker Jobs.
    pub worker_image: String,
    /// Admission budgets.
    pub admission: AdmissionLimits,
    /// Port for the /health endpoint.
    pub health_port: u16,
    /// Seconds between Kubernetes Job status polls.
    pub poll_interval_secs: u64,
}

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

impl Config {
    /// Read configuration from the environment, with sane local defaults.
    pub fn from_env() -> Self {
        let max_concurrent_jobs = env_usize("MAX_CONCURRENT_JOBS", 4);
        let max_active_pods = env_usize("MAX_ACTIVE_PODS", 16);
        let max_cpu_millicores = env_u64("MAX_CPU_MILLICORES", 8000);
        let max_memory_mib = env_u64("MAX_MEMORY_MIB", 8192);
        Self {
            nats_url: std::env::var("NATS_URL")
                .unwrap_or_else(|_| "nats://127.0.0.1:4222".to_string()),
            jobs_stream: std::env::var("NATS_STREAM_JOBS")
                .unwrap_or_else(|_| "COMPUTE_JOBS".to_string()),
            events_stream: std::env::var("NATS_STREAM_EVENTS")
                .unwrap_or_else(|_| "COMPUTE_EVENTS".to_string()),
            worker_namespace: std::env::var("WORKER_NAMESPACE")
                .unwrap_or_else(|_| "computeforge-workers".to_string()),
            worker_image: std::env::var("WORKER_IMAGE")
                .unwrap_or_else(|_| "computeforge/worker:latest".to_string()),
            admission: AdmissionLimits {
                max_concurrent_jobs,
                max_active_pods,
                max_cpu_millicores,
                max_memory_mib,
                max_workers_per_job: env_usize("MAX_WORKERS_PER_JOB", 16),
            },
            health_port: env_usize("HEALTH_PORT", 8081) as u16,
            poll_interval_secs: env_u64("POLL_INTERVAL_SECS", 2),
        }
    }
}
