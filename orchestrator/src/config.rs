//! Orchestrator configuration from environment variables.

/// Runtime configuration for the orchestrator.
#[derive(Debug, Clone)]
pub struct Config {
    /// NATS server URL, e.g. `nats://127.0.0.1:4222`.
    pub nats_url: String,
    /// JetStream stream holding job commands.
    pub jobs_stream: String,
    /// Kubernetes namespace worker Jobs are created in.
    pub worker_namespace: String,
    /// Maximum concurrently running jobs (admission policy).
    pub max_concurrent_jobs: usize,
    /// Maximum active worker pods across all jobs.
    pub max_active_pods: usize,
}

impl Config {
    /// Read configuration from the environment, with sane local defaults.
    pub fn from_env() -> Self {
        Self {
            nats_url: std::env::var("NATS_URL")
                .unwrap_or_else(|_| "nats://127.0.0.1:4222".to_string()),
            jobs_stream: std::env::var("NATS_STREAM_JOBS")
                .unwrap_or_else(|_| "COMPUTE_JOBS".to_string()),
            worker_namespace: std::env::var("WORKER_NAMESPACE")
                .unwrap_or_else(|_| "computeforge-workers".to_string()),
            max_concurrent_jobs: std::env::var("MAX_CONCURRENT_JOBS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(4),
            max_active_pods: std::env::var("MAX_ACTIVE_PODS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(16),
        }
    }
}
