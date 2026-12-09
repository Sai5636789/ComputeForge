//! ComputeForge orchestrator — distributed workload orchestration.
//!
//! Consumes durable job commands from NATS JetStream, admits them
//! against cluster budgets, provisions one Kubernetes Job per task via
//! kube-rs, monitors pod lifecycle and structured worker logs, aggregates
//! raw hit/sample counts, and publishes normalized lifecycle events that
//! Django persists.
//!
//! No cluster in this VM means Jobs cannot be created here: the service
//! starts, reports `kubernetes: unavailable` on /health, and fails
//! incoming jobs with the recorded reason `kubernetes_unavailable`
//! instead of stalling or pretending to run them. Live execution is
//! verified on the Mac.

mod admission;
mod aggregation;
mod config;
mod contracts;
mod engine;
mod events;
mod health;
mod k8s;
mod monitor;
mod naming;
mod partitioning;

use std::sync::Arc;

use tracing::{error, info};

use crate::config::Config;
use crate::engine::Engine;
use crate::events::EventPublisher;
use crate::k8s::KubeHandle;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("computeforge_orchestrator=info".parse()?),
        )
        .json()
        .init();

    let cfg = Config::from_env();
    info!(
        nats_url = %cfg.nats_url,
        worker_namespace = %cfg.worker_namespace,
        worker_image = %cfg.worker_image,
        max_concurrent_jobs = cfg.admission.max_concurrent_jobs,
        max_active_pods = cfg.admission.max_active_pods,
        "orchestrator starting"
    );

    // Cluster probe first: everything downstream depends on the answer.
    let kube = Arc::new(KubeHandle::probe(cfg.worker_namespace.clone()).await);
    if !kube.available {
        info!(
            reason = %kube.unavailable_reason.clone().unwrap_or_default(),
            "no kubernetes cluster: jobs will fail with kubernetes_unavailable"
        );
    }

    let client = async_nats::connect(&cfg.nats_url).await?;
    info!("connected to NATS at {}", cfg.nats_url);
    let js = async_nats::jetstream::new(client);
    let publisher = Arc::new(EventPublisher::new(js.clone()));

    let engine = Arc::new(Engine::new(cfg.clone(), js, kube.clone(), publisher));

    // Health endpoint (best effort: log and continue if the port is taken).
    let health_engine = engine.clone();
    let health_kube = kube.clone();
    let health_port = cfg.health_port;
    tokio::spawn(async move {
        if let Err(e) = health::serve_health(health_port, health_kube, health_engine).await {
            error!("health endpoint failed: {e}");
        }
    });

    let engine_task = {
        let engine = engine.clone();
        tokio::spawn(async move { engine.run().await })
    };

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            info!("SIGINT received: shutting down (cluster Jobs keep running; restart reconciles)");
        }
        _ = async {
            #[cfg(unix)]
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("SIGTERM handler")
                .recv()
                .await;
            #[cfg(not(unix))]
            std::future::pending::<()>().await;
        } => {
            info!("SIGTERM received: shutting down (cluster Jobs keep running; restart reconciles)");
        }
        result = engine_task => {
            match result {
                Ok(Ok(())) => info!("engine stopped cleanly"),
                Ok(Err(e)) => {
                    error!("engine failed: {e}");
                    return Err(e);
                }
                Err(e) => {
                    error!("engine task failed: {e}");
                    return Err(e.into());
                }
            }
        }
    }
    Ok(())
}
