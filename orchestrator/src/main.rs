//! ComputeForge orchestrator — distributed workload orchestration.
//!
//! Day 1: service skeleton. Connects to NATS JetStream, subscribes to job
//! commands, and logs what it receives. Workload partitioning, Kubernetes
//! Job provisioning, lifecycle monitoring, and result aggregation land in
//! the orchestration milestone.

mod config;
mod partitioning;

use tracing::{info, warn};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("computeforge_orchestrator=info".parse()?),
        )
        .json()
        .init();

    let cfg = config::Config::from_env();
    info!(
        nats_url = %cfg.nats_url,
        worker_namespace = %cfg.worker_namespace,
        max_concurrent_jobs = cfg.max_concurrent_jobs,
        "orchestrator starting"
    );

    match async_nats::connect(&cfg.nats_url).await {
        Ok(client) => {
            info!("connected to NATS at {}", cfg.nats_url);
            let js = async_nats::jetstream::new(client);
            match js.get_stream(&cfg.jobs_stream).await {
                Ok(stream) => info!(
                    "found JetStream stream {}",
                    stream.cached_info().config.name
                ),
                Err(err) => warn!(
                    "JetStream stream {} not found (Django creates it on first publish): {}",
                    cfg.jobs_stream, err
                ),
            }
        }
        Err(err) => {
            warn!("could not connect to NATS at {}: {}", cfg.nats_url, err);
        }
    }

    info!("orchestrator ready — awaiting job commands (Day 3 implements consumption)");
    tokio::signal::ctrl_c().await?;
    info!("orchestrator shutting down");
    Ok(())
}
