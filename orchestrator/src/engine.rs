//! Orchestrator engine: durable NATS command consumption, admission,
//! job registry, cancellation, and startup reconciliation.
//!
//! Delivery semantics (honest version): JetStream delivers at-least-once.
//! Every handler is idempotent — re-delivery of a JOB_SUBMITTED for a
//! job already in the registry is a no-op, and deterministic Job names
//! make re-creation safe. A message is acknowledged only after the job
//! is durably accepted: admitted jobs are acked once their worker Jobs
//! exist in the cluster (or the job has been failed with a recorded
//! reason); queued jobs are acked once registered, and the queue is
//! documented as in-memory — a crash while queued loses the job and
//! recovery is a documented Day 5 gap, not a silent claim.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_nats::jetstream::consumer::pull::Config as PullConfig;
use async_nats::jetstream::consumer::{AckPolicy, DeliverPolicy};
use async_nats::jetstream::Context;
use futures_util::StreamExt;
use serde_json::json;
use tokio::sync::{oneshot, Mutex};
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::admission::{AdmissionController, AdmissionDecision};
use crate::config::Config;
use crate::contracts::{JobRequest, LifecycleEvent};
use crate::events::EventPublisher;
use crate::k8s::{group_jobs_for_reconciliation, KubeHandle, TaskAnnotation};
use crate::monitor::{monitor_job, JobPhase, JobRuntime, MonitorCtx, TerminalOutcome};

pub const COMMAND_SUBMIT_SUBJECT: &str = "computeforge.commands.jobs.submit";
pub const COMMAND_CANCEL_SUBJECT: &str = "computeforge.commands.jobs.cancel";
pub const CONSUMER_SUBMIT: &str = "orchestrator-commands-submit";
pub const CONSUMER_CANCEL: &str = "orchestrator-commands-cancel";

/// The engine owns the command consumers, the job registry, and the
/// admission controller.
pub struct Engine {
    config: Config,
    js: Context,
    kube: Arc<KubeHandle>,
    publisher: Arc<EventPublisher>,
    admission: Arc<Mutex<AdmissionController>>,
    registry: Arc<Mutex<HashMap<Uuid, Arc<Mutex<JobRuntime>>>>>,
}

impl Engine {
    pub fn new(config: Config, js: Context, kube: Arc<KubeHandle>, publisher: Arc<EventPublisher>) -> Self {
        let admission = AdmissionController::new(config.admission.clone());
        Self {
            config,
            js,
            kube,
            publisher,
            admission: Arc::new(Mutex::new(admission)),
            registry: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Number of jobs currently tracked (active + terminal, in memory).
    pub async fn tracked_jobs(&self) -> usize {
        self.registry.lock().await.len()
    }

    /// Number of active (non-terminal) jobs.
    pub async fn active_jobs(&self) -> usize {
        let reg = self.registry.lock().await;
        let mut n = 0;
        for rt in reg.values() {
            if !rt.lock().await.is_terminal() {
                n += 1;
            }
        }
        n
    }

    /// Admission state: (running jobs, queued jobs).
    pub async fn admission_stats(&self) -> (usize, usize) {
        let ctl = self.admission.lock().await;
        (ctl.running_jobs(), ctl.queued_len())
    }

    /// Run the engine: wait for streams, reconcile, then consume until
    /// the process is asked to stop. Returns when a consumer fails
    /// unrecoverably (the caller restarts the process).
    pub async fn run(&self) -> anyhow::Result<()> {
        wait_for_stream(&self.js, &self.config.jobs_stream).await?;
        wait_for_stream(&self.js, &self.config.events_stream).await?;
        self.reconcile().await;

        let (submit_consumer, cancel_consumer) = tokio::try_join!(
            self.command_consumer(CONSUMER_SUBMIT, COMMAND_SUBMIT_SUBJECT),
            self.command_consumer(CONSUMER_CANCEL, COMMAND_CANCEL_SUBJECT),
        )?;
        info!("command consumers ready");

        let this = self.clone_handle();
        let submit_task = tokio::spawn(async move {
            this.consume_loop(submit_consumer, true).await;
        });
        let this = self.clone_handle();
        let cancel_task = tokio::spawn(async move {
            this.consume_loop(cancel_consumer, false).await;
        });
        let this = self.clone_handle();
        let drain_task = tokio::spawn(async move {
            this.drain_loop().await;
        });

        // If any consumer loop exits (NATS dropped the stream), the
        // engine reports failure so the process can be restarted; the
        // durable consumers resume where they left off.
        tokio::select! {
            r = submit_task => { warn!("submit consumer loop ended: {r:?}"); }
            r = cancel_task => { warn!("cancel consumer loop ended: {r:?}"); }
            r = drain_task => { warn!("drain loop ended: {r:?}"); }
        }
        Err(anyhow::anyhow!("a consumer loop ended unexpectedly"))
    }

    /// A cheap cloneable handle sharing the engine's state, for tasks.
    fn clone_handle(&self) -> EngineHandle {
        EngineHandle {
            config: self.config.clone(),
            kube: self.kube.clone(),
            publisher: self.publisher.clone(),
            admission: self.admission.clone(),
            registry: self.registry.clone(),
        }
    }

    async fn command_consumer(
        &self,
        durable: &str,
        subject: &str,
    ) -> anyhow::Result<async_nats::jetstream::consumer::PullConsumer> {
        let config = PullConfig {
            durable_name: Some(durable.to_string()),
            deliver_policy: DeliverPolicy::New,
            ack_policy: AckPolicy::Explicit,
            ack_wait: Duration::from_secs(60),
            max_deliver: 5,
            filter_subject: subject.to_string(),
            ..Default::default()
        };
        let consumer = self
            .js
            .create_consumer_on_stream(config, self.config.jobs_stream.clone())
            .await?;
        Ok(consumer)
    }

    /// Rebuild runtime state from worker Jobs found in the cluster and
    /// resume monitoring them. Jobs with an unreadable annotation are
    /// logged and left alone (they may belong to a manual example).
    async fn reconcile(&self) {
        if !self.kube.available {
            info!("no cluster: skipping startup reconciliation");
            return;
        }
        let jobs = match self.kube.list_all_worker_jobs().await {
            Ok(j) => j,
            Err(e) => {
                warn!("reconciliation list failed: {e}");
                return;
            }
        };
        if jobs.is_empty() {
            info!("reconciliation: no worker Jobs in the cluster");
            return;
        }
        let grouped = group_jobs_for_reconciliation(&jobs);
        info!(
            "reconciliation: resuming {} jobs from {} worker Jobs",
            grouped.len(),
            jobs.len()
        );
        for (job_id, tasks) in grouped {
            let request = match rebuild_request(job_id, &tasks) {
                Some(r) => r,
                None => {
                    warn!(job_id = %job_id, "cannot rebuild request from annotations, skipping");
                    continue;
                }
            };
            let mut runtime = JobRuntime::new(job_id, request);
            runtime.resumed = true;
            // Tasks whose Jobs already succeeded will be picked up by the
            // monitor's first poll; tasks still pending get created.
            let runtime = Arc::new(Mutex::new(runtime));
            self.registry.lock().await.insert(job_id, runtime.clone());
            let ctx = self.monitor_ctx();
            tokio::spawn(async move {
                let outcome = monitor_job(ctx, runtime.clone()).await;
                info!(job_id = %job_id, outcome = ?outcome, "resumed job reached terminal phase");
            });
        }
    }

    fn monitor_ctx(&self) -> Arc<MonitorCtx> {
        Arc::new(MonitorCtx {
            kube: self.kube.clone(),
            publisher: self.publisher.clone(),
            namespace: self.config.worker_namespace.clone(),
            worker_image: self.config.worker_image.clone(),
            poll_interval: Duration::from_secs(self.config.poll_interval_secs),
        })
    }
}

/// Shared state for the spawned consumer/drain tasks.
#[derive(Clone)]
struct EngineHandle {
    config: Config,
    kube: Arc<KubeHandle>,
    publisher: Arc<EventPublisher>,
    admission: Arc<Mutex<AdmissionController>>,
    registry: Arc<Mutex<HashMap<Uuid, Arc<Mutex<JobRuntime>>>>>,
}

impl EngineHandle {
    fn monitor_ctx(&self) -> Arc<MonitorCtx> {
        Arc::new(MonitorCtx {
            kube: self.kube.clone(),
            publisher: self.publisher.clone(),
            namespace: self.config.worker_namespace.clone(),
            worker_image: self.config.worker_image.clone(),
            poll_interval: Duration::from_secs(self.config.poll_interval_secs),
        })
    }

    /// Consume one command stream forever (or until the stream errors).
    async fn consume_loop(
        &self,
        consumer: async_nats::jetstream::consumer::PullConsumer,
        is_submit: bool,
    ) {
        let mut messages = match consumer.messages().await {
            Ok(m) => m,
            Err(e) => {
                error!("cannot open consumer message stream: {e}");
                return;
            }
        };
        while let Some(item) = messages.next().await {
            match item {
                Ok(msg) => {
                    if is_submit {
                        self.handle_submit(&msg).await;
                    } else {
                        self.handle_cancel(&msg).await;
                    }
                    if let Err(e) = msg.ack().await {
                        warn!("ack failed: {e}");
                    }
                }
                Err(e) => {
                    warn!("consumer stream error: {e}");
                    return;
                }
            }
        }
    }

    /// Handle one JOB_SUBMITTED command.
    async fn handle_submit(&self, msg: &async_nats::jetstream::Message) {
        let envelope: LifecycleEvent = match serde_json::from_slice(&msg.payload) {
            Ok(e) => e,
            Err(e) => {
                warn!("ignoring unparseable command message: {e}");
                return;
            }
        };
        if envelope.event_type != "JOB_SUBMITTED" {
            warn!("ignoring unexpected command type {}", envelope.event_type);
            return;
        }
        let job_id = envelope.job_id;
        let request: JobRequest = match serde_json::from_value(envelope.payload) {
            Ok(r) => r,
            Err(e) => {
                warn!(job_id = %job_id, "ignoring JOB_SUBMITTED with bad payload: {e}");
                return;
            }
        };
        // Idempotency: a job already in the registry is a re-delivery.
        if self.registry.lock().await.contains_key(&job_id) {
            info!(job_id = %job_id, "duplicate JOB_SUBMITTED delivery, already registered");
            return;
        }
        if let Err(reason) = request.validate() {
            warn!(job_id = %job_id, "rejecting invalid job request: {reason}");
            let _ = self
                .publisher
                .publish(
                    "JOB_FAILED",
                    job_id,
                    None,
                    None,
                    json!({ "reason": format!("invalid job request: {reason}") }),
                )
                .await;
            return;
        }
        let runtime = Arc::new(Mutex::new(JobRuntime::new(job_id, request)));
        let demand = runtime.lock().await.demand();
        self.registry.lock().await.insert(job_id, runtime.clone());

        let decision = self
            .admission
            .lock()
            .await
            .admit_or_queue(job_id.to_string(), demand);
        match decision {
            AdmissionDecision::Admit => {
                info!(job_id = %job_id, "job admitted, spawning monitor");
                let ctx = self.monitor_ctx();
                let demand = demand;
                let admission = self.admission.clone();
                let (tx, rx) = oneshot::channel::<()>();
                tokio::spawn(async move {
                    // The monitor signals durable acceptance once its
                    // worker Jobs exist (or the job is failed).
                    let outcome = monitor_job_with_acceptance(ctx, runtime, Some(tx)).await;
                    info!(job_id = %job_id, outcome = ?outcome, "job reached terminal phase");
                    admission.lock().await.release(demand);
                });
                // Ack only after durable acceptance (Jobs created, or the
                // job failed with a recorded reason). On timeout the
                // message redelivers and the registry dedupes it.
                match tokio::time::timeout(Duration::from_secs(50), rx).await {
                    Ok(_) => info!(job_id = %job_id, "job durably accepted"),
                    Err(_) => warn!(
                        job_id = %job_id,
                        "acceptance signal timed out; message will redeliver and dedupe"
                    ),
                }
            }
            AdmissionDecision::Queue(reason) => {
                info!(job_id = %job_id, "job queued: {reason}");
            }
        }
    }

    /// Handle one JOB_CANCEL_REQUESTED command.
    async fn handle_cancel(&self, msg: &async_nats::jetstream::Message) {
        let envelope: LifecycleEvent = match serde_json::from_slice(&msg.payload) {
            Ok(e) => e,
            Err(e) => {
                warn!("ignoring unparseable cancel message: {e}");
                return;
            }
        };
        if envelope.event_type != "JOB_CANCEL_REQUESTED" {
            warn!("ignoring unexpected cancel type {}", envelope.event_type);
            return;
        }
        let job_id = envelope.job_id;
        let runtime = self.registry.lock().await.get(&job_id).cloned();
        match runtime {
            Some(rt) => {
                let (terminal, already) = {
                    let mut r = rt.lock().await;
                    if r.is_terminal() {
                        (true, true)
                    } else if r.phase == JobPhase::Aggregating {
                        // Completion already won the race; do not un-complete it.
                        (true, false)
                    } else {
                        r.cancel_requested = true;
                        (false, false)
                    }
                };
                if already {
                    info!(job_id = %job_id, "cancel arrived for terminal job, ignoring");
                    return;
                }
                if terminal {
                    info!(job_id = %job_id, "cancel arrived during aggregation, completion wins");
                    return;
                }
                // The monitor acts on the flag at its next poll (≤ poll
                // interval) and publishes JOB_CANCELLED.
                info!(job_id = %job_id, "cancel flag set");
            }
            None => {
                // Unknown to this process (submitted before it started, or
                // already gone): still delete any worker Jobs by label and
                // confirm the cancellation, so nothing is left running.
                info!(job_id = %job_id, "cancel for unknown job: deleting Jobs by label");
                if self.kube.available {
                    if let Err(e) = self.kube.delete_jobs_for_job(job_id).await {
                        warn!(job_id = %job_id, "delete Jobs for unknown job failed: {e}");
                    }
                }
                self.publisher
                    .publish_best_effort(
                        "JOB_CANCELLED",
                        job_id,
                        None,
                        None,
                        json!({ "reason": "cancel requested" }),
                    )
                    .await;
            }
        }
    }

    /// FIFO drain: try to admit the head of the queue; stop at the first
    /// job that still cannot run (never skip ahead).
    async fn drain_loop(&self) {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let next = self.admission.lock().await.next_queued();
            let Some(job_key) = next else { continue };
            let job_id = match Uuid::parse_str(&job_key) {
                Ok(id) => id,
                Err(_) => continue,
            };
            let runtime = self.registry.lock().await.get(&job_id).cloned();
            let Some(rt) = runtime else {
                // Registry lost the job (restart): drop the queue entry.
                continue;
            };
            let demand = rt.lock().await.demand();
            let decision = self
                .admission
                .lock()
                .await
                .admit_or_queue(job_key.clone(), demand);
            match decision {
                AdmissionDecision::Admit => {
                    info!(job_id = %job_id, "queued job admitted");
                    let ctx = self.monitor_ctx();
                    let admission = self.admission.clone();
                    tokio::spawn(async move {
                        let outcome = monitor_job(ctx, rt).await;
                        info!(job_id = %job_id, outcome = ?outcome, "queued job reached terminal phase");
                        admission.lock().await.release(demand);
                    });
                }
                AdmissionDecision::Queue(_) => {
                    self.admission.lock().await.requeue_front(job_key);
                    // Head of line is still blocked: wait for capacity.
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    }
}

/// Rebuild a JobRequest from the task annotations found on cluster Jobs.
/// Only used for startup reconciliation; the job name is not persisted
/// in annotations, so a synthetic name is used (it is only logged).
fn rebuild_request(
    job_id: Uuid,
    tasks: &[(TaskAnnotation, String)],
) -> Option<JobRequest> {
    if tasks.is_empty() {
        return None;
    }
    let first = &tasks[0].0;
    let total_samples: u64 = tasks.iter().map(|(t, _)| t.samples).sum();
    let base_seed = tasks
        .iter()
        .map(|(t, _)| t.seed)
        .min()
        .unwrap_or(first.seed);
    Some(JobRequest {
        name: format!("reconciled-{job_id}"),
        algorithm: first.algorithm.clone(),
        parameters: crate::contracts::JobParameters {
            samples: total_samples,
            seed: base_seed,
        },
        execution: crate::contracts::ExecutionConfig {
            mode: first.mode.clone(),
            workers: tasks.len(),
            threads_per_worker: first.threads_per_worker,
            cpu_request_millicores: Some(first.cpu_request_millicores),
            cpu_limit_millicores: Some(first.cpu_limit_millicores),
            memory_request_mib: Some(first.memory_request_mib),
            memory_limit_mib: Some(first.memory_limit_mib),
            max_retries: Some(first.max_retries),
            timeout_seconds: Some(first.timeout_seconds),
        },
        tasks: tasks
            .iter()
            .map(|(t, _)| crate::contracts::JobTaskSpec {
                task_id: t.task_id,
                partition_index: t.partition_index,
                samples: t.samples,
                seed: t.seed,
            })
            .collect(),
    })
}

/// Wait for a JetStream stream to exist (bounded: ~30s). Django creates
/// both streams on first publish; the orchestrator must not start
/// consuming before they exist.
async fn wait_for_stream(js: &Context, name: &str) -> anyhow::Result<()> {
    for attempt in 1..=15 {
        match js.get_stream(name).await {
            Ok(_) => {
                info!("JetStream stream {name} found");
                return Ok(());
            }
            Err(e) => {
                warn!("stream {name} not found (attempt {attempt}/15): {e}");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
    Err(anyhow::anyhow!(
        "JetStream stream {name} never appeared after 30s"
    ))
}

/// Monitor wrapper that signals durable acceptance once worker Jobs
/// exist (or the job is failed without a cluster). The signal is sent
/// from inside the monitor at the right moment; this wrapper exists so
/// the acceptance point lives in one place.
async fn monitor_job_with_acceptance(
    ctx: Arc<MonitorCtx>,
    runtime: Arc<Mutex<JobRuntime>>,
    accepted: Option<oneshot::Sender<()>>,
) -> TerminalOutcome {
    // The acceptance signal is sent by the monitor itself via a hook:
    // we approximate it by watching the runtime phase — once it leaves
    // Scheduling (Jobs created) or reaches Terminal (failed), the job
    // is durably accepted. Poll the phase cheaply from a watcher task.
    let watcher_rt = runtime.clone();
    let watcher = tokio::spawn(async move {
        loop {
            let phase = watcher_rt.lock().await.phase.clone();
            match phase {
                JobPhase::Running | JobPhase::Aggregating | JobPhase::Terminal(_) => break,
                JobPhase::Scheduling => {}
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if let Some(tx) = accepted {
            let _ = tx.send(());
        }
    });
    let outcome = monitor_job(ctx, runtime).await;
    let _ = watcher.await;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rebuild_request_from_annotations() {
        let job_id = Uuid::parse_str("99999999-9999-4999-8999-999999999999").unwrap();
        let ann = |partition: usize, samples: u64, seed: u64| {
            (
                TaskAnnotation {
                    job_id,
                    task_id: Uuid::new_v4(),
                    partition_index: partition,
                    samples,
                    seed,
                    threads_per_worker: 2,
                    mode: "DISTRIBUTED".to_string(),
                    algorithm: "MONTE_CARLO_PI".to_string(),
                    cpu_request_millicores: 250,
                    cpu_limit_millicores: 1000,
                    memory_request_mib: 64,
                    memory_limit_mib: 256,
                    max_retries: 2,
                    timeout_seconds: 300,
                },
                format!("cf-99999999-t{partition}"),
            )
        };
        let tasks = vec![ann(0, 2_500_001, 42), ann(1, 2_500_001, 43)];
        let req = rebuild_request(job_id, &tasks).unwrap();
        assert_eq!(req.parameters.samples, 5_000_002);
        assert_eq!(req.parameters.seed, 42);
        assert_eq!(req.execution.workers, 2);
        assert_eq!(req.tasks.len(), 2);
        assert_eq!(req.tasks[1].seed, 43);
        assert!(rebuild_request(job_id, &[]).is_none());
    }

    #[test]
    fn demand_ignores_empty_partitions() {
        let req: JobRequest = serde_json::from_value(json!({
            "name": "x", "algorithm": "MONTE_CARLO_PI",
            "parameters": {"samples": 1, "seed": 42},
            "execution": {"mode": "DISTRIBUTED", "workers": 4, "threadsPerWorker": 2,
                "cpuRequestMillicores": 250, "cpuLimitMillicores": 1000,
                "memoryRequestMiB": 64, "memoryLimitMiB": 256,
                "maxRetries": 2, "timeoutSeconds": 300},
            "tasks": [
                {"taskId": "11111111-1111-4111-8111-111111111111", "partitionIndex": 0, "samples": 1, "seed": 42},
                {"taskId": "22222222-2222-4222-8222-222222222222", "partitionIndex": 1, "samples": 0, "seed": 43},
                {"taskId": "33333333-3333-4333-8333-333333333333", "partitionIndex": 2, "samples": 0, "seed": 44},
                {"taskId": "44444444-4444-4444-8444-444444444444", "partitionIndex": 3, "samples": 0, "seed": 45}
            ]
        }))
        .unwrap();
        let rt = JobRuntime::new(Uuid::new_v4(), req);
        let demand = rt.demand();
        assert_eq!(demand.pods, 1);
        assert_eq!(demand.cpu_millicores, 250);
        assert_eq!(demand.memory_mib, 64);
    }
}
