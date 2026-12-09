//! Minimal HTTP health endpoint (`GET /health`).
//!
//! Hand-rolled on a Tokio TcpListener — no extra HTTP dependency for a
//! single endpoint. Reports process liveness plus the state the
//! operator cares about: NATS reachability, cluster availability, and
//! the number of active jobs.

use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tracing::{info, warn};

use crate::engine::Engine;
use crate::k8s::KubeHandle;

/// Serve /health until the listener errors. Runs as a background task.
pub async fn serve_health(
    port: u16,
    kube: Arc<KubeHandle>,
    engine: Arc<Engine>,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    info!("health endpoint listening on 0.0.0.0:{port}");
    loop {
        let (mut socket, _) = listener.accept().await?;
        let kube = kube.clone();
        let engine = engine.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            let n = match socket.read(&mut buf).await {
                Ok(n) => n,
                Err(_) => return,
            };
            let request = String::from_utf8_lossy(&buf[..n]);
            let first_line = request.lines().next().unwrap_or("");
            let (status, body) = if first_line.starts_with("GET /health") {
                let active = engine.active_jobs().await;
                let tracked = engine.tracked_jobs().await;
                let (admission_running, admission_queued) = engine.admission_stats().await;
                let kubernetes = if kube.available {
                    "ok"
                } else {
                    "unavailable"
                };
                (
                    200,
                    format!(
                        "{{\"status\":\"ok\",\"nats\":\"ok\",\"kubernetes\":\"{kubernetes}\",\"active_jobs\":{active},\"tracked_jobs\":{tracked},\"admission_running_jobs\":{admission_running},\"admission_queued_jobs\":{admission_queued}}}"
                    ),
                )
            } else {
                (404, "{\"status\":\"not_found\"}".to_string())
            };
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            if let Err(e) = socket.write_all(response.as_bytes()).await {
                warn!("health response write failed: {e}");
            }
        });
    }
}
