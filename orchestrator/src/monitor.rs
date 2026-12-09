//! Per-job monitoring: create worker Jobs, watch them, read logs,
//! forward progress, accept results, aggregate, and publish terminal
//! events.
//!
//! Retry policy (one authoritative mechanism): Kubernetes Job
//! `backoffLimit` retries failed pods. Rust never creates a second Job
//! for a failed task — it watches the one Job until it succeeds or the
//! backoff is exhausted. A Job that succeeds but yields a malformed or
//! missing RESULT is a task failure (recorded with the real reason),
//! never a silent retry.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::sync::Mutex;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::admission::JobDemand;
use crate::aggregation::Aggregator;
use crate::contracts::{parse_worker_line, JobRequest, JobTaskSpec, WorkerLogLine, WorkerResult};
use crate::events::EventPublisher;
use crate::k8s::{
    build_worker_job, failed_pod_count, interpret_job_status, pod_failure_reason, JobOutcome,
    KubeHandle,
};
use crate::naming::worker_job_name;

/// Terminal outcomes for a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalOutcome {
    Completed,
    Failed(String),
    Cancelled,
    TimedOut,
}

/// Phase of one job's runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobPhase {
    Scheduling,
    Running,
    Aggregating,
    Terminal(TerminalOutcome),
}

/// Phase of one task's runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskPhase {
    Pending,
    Submitted,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

/// Runtime state for one task.
#[derive(Debug)]
pub struct TaskRuntime {
    pub spec: JobTaskSpec,
    pub k8s_name: String,
    pub phase: TaskPhase,
    /// Kubernetes attempt counter: 1 + failed pods observed so far.
    pub attempt: u32,
    /// Watermark of forwarded completedSamples (progress is monotonic).
    pub last_progress: u64,
    /// Current completed samples (for overall progress math).
    pub completed_samples: u64,
    pub failure_reason: Option<String>,
    pub started_at: Option<Instant>,
}

/// Runtime state for one job.
#[derive(Debug)]
pub struct JobRuntime {
    pub job_id: Uuid,
    pub request: JobRequest,
    pub tasks: Vec<TaskRuntime>,
    pub phase: JobPhase,
    pub aggregator: Aggregator,
    pub started_at: Instant,
    pub failure_count: u32,
    pub retry_count: u32,
    /// Set by the cancel handler; the monitor acts on it at the next poll.
    pub cancel_requested: bool,
    /// True when this runtime was rebuilt from cluster Jobs after a restart.
    pub resumed: bool,
}

impl JobRuntime {
    pub fn new(job_id: Uuid, request: JobRequest) -> Self {
        let aggregator = Aggregator::new(request.parameters.samples);
        let tasks = request
            .tasks
            .iter()
            .map(|spec| TaskRuntime {
                spec: spec.clone(),
                k8s_name: worker_job_name(job_id, spec.partition_index),
                phase: TaskPhase::Pending,
                attempt: 1,
                last_progress: 0,
                completed_samples: 0,
                failure_reason: None,
                started_at: None,
            })
            .collect();
        Self {
            job_id,
            request,
            tasks,
            phase: JobPhase::Scheduling,
            aggregator,
            started_at: Instant::now(),
            failure_count: 0,
            retry_count: 0,
            cancel_requested: false,
            resumed: false,
        }
    }

    /// Cluster demand of this job (zero-sample tasks need no pod).
    pub fn demand(&self) -> JobDemand {
        let pods = self.tasks.iter().filter(|t| t.spec.samples > 0).count();
        JobDemand {
            pods,
            cpu_millicores: pods as u64 * self.request.cpu_request_millicores() as u64,
            memory_mib: pods as u64 * self.request.memory_request_mib() as u64,
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self.phase, JobPhase::Terminal(_))
    }

    /// Overall progress across tasks: completed samples / total samples.
    pub fn overall_progress(&self) -> f64 {
        let total = self.request.parameters.samples as f64;
        if total == 0.0 {
            return 0.0;
        }
        let done: u64 = self.tasks.iter().map(|t| t.completed_samples).sum();
        done as f64 / total
    }
}

/// Shared context for monitors.
pub struct MonitorCtx {
    pub kube: Arc<KubeHandle>,
    pub publisher: Arc<EventPublisher>,
    pub namespace: String,
    pub worker_image: String,
    pub poll_interval: Duration,
}

/// Run one job's monitor to a terminal phase. Returns the outcome.
/// The caller (engine) releases admission demand afterwards.
pub async fn monitor_job(ctx: Arc<MonitorCtx>, runtime: Arc<Mutex<JobRuntime>>) -> TerminalOutcome {
    let job_id = runtime.lock().await.job_id;
    info!(job_id = %job_id, "monitor started");

    // --- Scheduling: create one Job per non-empty task. ---
    {
        let mut rt = runtime.lock().await;
        rt.phase = JobPhase::Scheduling;
    }
    let _ = ctx
        .publisher
        .publish("JOB_SCHEDULING", job_id, None, None, json!({}))
        .await;

    if !ctx.kube.available {
        let reason = format!(
            "kubernetes_unavailable: {}",
            ctx.kube
                .unavailable_reason
                .clone()
                .unwrap_or_else(|| "no cluster".to_string())
        );
        warn!(job_id = %job_id, "no cluster: failing job");
        let outcome = TerminalOutcome::Failed(reason.clone());
        ctx.publisher
            .publish_best_effort(
                "JOB_FAILED",
                job_id,
                None,
                None,
                json!({ "reason": reason }),
            )
            .await;
        let mut rt = runtime.lock().await;
        rt.phase = JobPhase::Terminal(outcome.clone());
        return outcome;
    }

    // Create Jobs (idempotent: an existing Job is reused).
    let mut creation_failed: Option<String> = None;
    for i in 0..runtime.lock().await.tasks.len() {
        let (spec, k8s_name, phase) = {
            let rt = runtime.lock().await;
            let t = &rt.tasks[i];
            (t.spec.clone(), t.k8s_name.clone(), t.phase.clone())
        };
        if phase != TaskPhase::Pending {
            continue;
        }
        if spec.samples == 0 {
            // Zero-sample partition: trivially complete, no pod needed.
            complete_empty_task(&ctx, &runtime, i).await;
            continue;
        }
        let request = runtime.lock().await.request.clone();
        let job_spec = match build_worker_job(&request, &spec, job_id, &ctx.namespace, &ctx.worker_image) {
            Ok(j) => j,
            Err(e) => {
                creation_failed = Some(format!("job spec build failed: {e}"));
                break;
            }
        };
        match ctx.kube.get_job(&k8s_name).await {
            Ok(Some(_)) => {
                info!(job_id = %job_id, task = i, "worker Job already exists, resuming");
            }
            Ok(None) => match ctx.kube.create_job(&job_spec).await {
                Ok(_) => info!(job_id = %job_id, task = i, "worker Job created"),
                Err(e) => {
                    // A 409 (already exists) is a race, not a failure.
                    let msg = e.to_string();
                    if msg.contains("AlreadyExists") || msg.contains("already exists") {
                        info!(job_id = %job_id, task = i, "worker Job already exists (race)");
                    } else {
                        creation_failed = Some(format!("create Job failed: {e}"));
                        break;
                    }
                }
            },
            Err(e) => {
                creation_failed = Some(format!("get Job failed: {e}"));
                break;
            }
        }
        {
            let mut rt = runtime.lock().await;
            rt.tasks[i].phase = TaskPhase::Submitted;
            rt.tasks[i].started_at = Some(Instant::now());
        }
        if !runtime.lock().await.resumed {
            let task_id = spec.task_id;
            ctx.publisher
                .publish_best_effort(
                    "TASK_CREATED",
                    job_id,
                    Some(task_id),
                    Some(1),
                    json!({
                        "partitionIndex": spec.partition_index,
                        "samples": spec.samples,
                        "seed": spec.seed,
                        "k8sJobName": k8s_name,
                    }),
                )
                .await;
        }
    }

    if let Some(reason) = creation_failed {
        error!(job_id = %job_id, "job creation failed: {reason}");
        let outcome = TerminalOutcome::Failed(reason.clone());
        fail_job(&ctx, &runtime, reason).await;
        return outcome;
    }

    {
        let mut rt = runtime.lock().await;
        rt.phase = JobPhase::Running;
    }
    let _ = ctx
        .publisher
        .publish("JOB_STARTED", job_id, None, None, json!({}))
        .await;

    // --- Poll loop. ---
    loop {
        // Cancellation wins over everything else, except a job that
        // already reached a terminal phase.
        if runtime.lock().await.cancel_requested {
            return cancel_job(&ctx, &runtime).await;
        }
        if runtime.lock().await.is_terminal() {
            if let JobPhase::Terminal(outcome) = runtime.lock().await.phase.clone() {
                return outcome;
            }
        }

        let mut any_failed: Option<String> = None;
        let mut any_deadline = false;

        for i in 0..runtime.lock().await.tasks.len() {
            let phase = runtime.lock().await.tasks[i].phase.clone();
            if !matches!(phase, TaskPhase::Submitted | TaskPhase::Running) {
                continue;
            }
            let (spec, k8s_name) = {
                let rt = runtime.lock().await;
                (rt.tasks[i].spec.clone(), rt.tasks[i].k8s_name.clone())
            };
            let job = match ctx.kube.get_job(&k8s_name).await {
                Ok(Some(j)) => j,
                Ok(None) => {
                    // The Job vanished (deleted out-of-band): treat as a
                    // failure with the real reason.
                    let reason = "worker Job disappeared from the cluster".to_string();
                    mark_task_failed(&ctx, &runtime, i, reason.clone()).await;
                    any_failed = Some(reason);
                    continue;
                }
                Err(e) => {
                    warn!(job_id = %job_id, task = i, "get Job failed: {e}");
                    continue;
                }
            };
            match interpret_job_status(&job) {
                JobOutcome::Running => {
                    observe_running_task(&ctx, &runtime, i, &job).await;
                }
                JobOutcome::Succeeded => {
                    handle_succeeded_task(&ctx, &runtime, i, &spec).await;
                }
                JobOutcome::Failed { reason } => {
                    let detailed = detailed_failure_reason(&ctx, &k8s_name).await.unwrap_or(reason);
                    mark_task_failed(&ctx, &runtime, i, detailed.clone()).await;
                    any_failed = Some(detailed);
                }
                JobOutcome::DeadlineExceeded => {
                    mark_task_failed(&ctx, &runtime, i, "deadline exceeded".to_string()).await;
                    any_deadline = true;
                }
            }
            // Retry detection: failed pods without a terminal condition.
            let failed_pods = failed_pod_count(&job);
            if failed_pods > 0 {
                let (needs_retry_event, task_id, attempt) = {
                    let mut rt = runtime.lock().await;
                    let observed_attempt = (failed_pods as u32) + 1;
                    let task = &mut rt.tasks[i];
                    let should_retry = observed_attempt > task.attempt
                        && matches!(task.phase, TaskPhase::Running | TaskPhase::Submitted);
                    let task_id = task.spec.task_id;
                    if should_retry {
                        task.attempt = observed_attempt;
                        rt.retry_count += 1;
                        (true, task_id, observed_attempt)
                    } else {
                        (false, task_id, task.attempt)
                    }
                };
                if needs_retry_event {
                    ctx.publisher
                        .publish_best_effort(
                            "TASK_RETRYING",
                            job_id,
                            Some(task_id),
                            Some(attempt),
                            json!({ "reason": "pod failed, Kubernetes retrying", "attempt": attempt }),
                        )
                        .await;
                }
            }
        }

        if any_deadline {
            let outcome = TerminalOutcome::TimedOut;
            ctx.publisher
                .publish_best_effort(
                    "JOB_TIMED_OUT",
                    job_id,
                    None,
                    None,
                    json!({ "reason": "a task exceeded its execution deadline" }),
                )
                .await;
            let mut rt = runtime.lock().await;
            rt.phase = JobPhase::Terminal(outcome.clone());
            return outcome;
        }
        if let Some(reason) = any_failed {
            let outcome = TerminalOutcome::Failed(reason.clone());
            fail_job(&ctx, &runtime, reason).await;
            return outcome;
        }

        // All tasks succeeded?
        let all_done = {
            let rt = runtime.lock().await;
            rt.tasks
                .iter()
                .all(|t| matches!(t.phase, TaskPhase::Succeeded))
        };
        if all_done {
            return finish_aggregation(&ctx, &runtime).await;
        }

        tokio::time::sleep(ctx.poll_interval).await;
    }
}

/// A zero-sample partition contributes nothing: accept a 0/0 result
/// without creating a pod.
async fn complete_empty_task(ctx: &Arc<MonitorCtx>, runtime: &Arc<Mutex<JobRuntime>>, i: usize) {
    let job_id = runtime.lock().await.job_id;
    let (spec, task_id) = {
        let mut rt = runtime.lock().await;
        rt.tasks[i].phase = TaskPhase::Succeeded;
        (rt.tasks[i].spec.clone(), rt.tasks[i].spec.task_id)
    };
    let zero = WorkerResult {
        job_id,
        task_id,
        samples: 0,
        hits: 0,
        estimated_pi: 0.0,
        absolute_error: 0.0,
        compute_duration_ms: 0,
        mode: "DISTRIBUTED".to_string(),
        worker_id: "none (empty partition)".to_string(),
    };
    {
        let mut rt = runtime.lock().await;
        rt.aggregator.accept(&spec, &zero, 1);
        rt.tasks[i].completed_samples = 0;
    }
    ctx.publisher
        .publish_best_effort(
            "TASK_CREATED",
            job_id,
            Some(task_id),
            Some(1),
            json!({ "partitionIndex": spec.partition_index, "samples": 0, "seed": spec.seed }),
        )
        .await;
    ctx.publisher
        .publish_best_effort(
            "TASK_COMPLETED",
            job_id,
            Some(task_id),
            Some(1),
            json!({ "samples": 0, "hits": 0, "estimatedPi": 0.0 }),
        )
        .await;
}

/// Extract the first RESULT record from a pod log. Malformed non-RESULT
/// lines are tolerated — a bad PROGRESS line must not kill a valid
/// result — but a missing RESULT is an error, carrying the first
/// malformed line's reason when there is one.
pub fn extract_result_from_log(log: &str) -> Result<WorkerResult, String> {
    let mut malformed: Option<String> = None;
    for line in log.lines() {
        match parse_worker_line(line) {
            Ok(Some(WorkerLogLine::Result(r))) => return Ok(r),
            Ok(_) => {}
            Err(e) => {
                if malformed.is_none() {
                    malformed = Some(e);
                }
            }
        }
    }
    Err(malformed.unwrap_or_else(|| "no RESULT record in pod log".to_string()))
}

/// Read a running task's pod log and forward new PROGRESS lines.
async fn observe_running_task(
    ctx: &Arc<MonitorCtx>,
    runtime: &Arc<Mutex<JobRuntime>>,
    i: usize,
    job: &k8s_openapi::api::batch::v1::Job,
) {
    let job_id = runtime.lock().await.job_id;
    let k8s_name = runtime.lock().await.tasks[i].k8s_name.clone();
    // Mark Running + TASK_STARTED on first observation.
    let became_running = {
        let mut rt = runtime.lock().await;
        if rt.tasks[i].phase == TaskPhase::Submitted {
            rt.tasks[i].phase = TaskPhase::Running;
            true
        } else {
            false
        }
    };
    if became_running {
        let task_id = runtime.lock().await.tasks[i].spec.task_id;
        ctx.publisher
            .publish_best_effort(
                "TASK_STARTED",
                job_id,
                Some(task_id),
                Some(runtime.lock().await.tasks[i].attempt),
                json!({ "k8sJobName": k8s_name }),
            )
            .await;
    }
    let _ = job; // status already interpreted by the caller
    let pods = match ctx
        .kube
        .list_pods(&format!("job-name={k8s_name}"))
        .await
    {
        Ok(p) => p,
        Err(e) => {
            warn!(job_id = %job_id, task = i, "list pods failed: {e}");
            return;
        }
    };
    let running = pods.iter().find(|p| {
        p.status
            .as_ref()
            .and_then(|s| s.phase.as_deref())
            .map(|ph| ph == "Running")
            .unwrap_or(false)
    });
    let Some(pod) = running else { return };
    let pod_name = match pod.metadata.name.as_deref() {
        Some(n) => n.to_string(),
        None => return,
    };
    let log = match ctx.kube.read_pod_log(&pod_name).await {
        Ok(l) => l,
        Err(e) => {
            warn!(job_id = %job_id, task = i, "read pod log failed: {e}");
            return;
        }
    };
    forward_progress(ctx, runtime, i, &log).await;
}

/// Forward PROGRESS lines newer than the watermark as TASK_PROGRESS.
async fn forward_progress(
    ctx: &Arc<MonitorCtx>,
    runtime: &Arc<Mutex<JobRuntime>>,
    i: usize,
    log: &str,
) {
    let job_id = runtime.lock().await.job_id;
    let (task_id, total) = {
        let rt = runtime.lock().await;
        (rt.tasks[i].spec.task_id, rt.tasks[i].spec.samples)
    };
    let mut newest: Option<u64> = None;
    for line in log.lines() {
        match parse_worker_line(line) {
            Ok(Some(WorkerLogLine::Progress {
                completed_samples, ..
            })) => {
                if completed_samples <= total {
                    newest = Some(newest.map_or(completed_samples, |n: u64| n.max(completed_samples)));
                }
            }
            Ok(_) => {}
            Err(_) => {} // malformed lines are handled at result time, not mid-run
        }
    }
    let Some(completed) = newest else { return };
    let watermark = runtime.lock().await.tasks[i].last_progress;
    if completed <= watermark {
        return;
    }
    {
        let mut rt = runtime.lock().await;
        rt.tasks[i].last_progress = completed;
        rt.tasks[i].completed_samples = completed;
        let overall = rt.overall_progress();
        let overall_done: u64 = rt.tasks.iter().map(|t| t.completed_samples).sum();
        drop(rt);
        ctx.publisher
            .publish_best_effort(
                "TASK_PROGRESS",
                job_id,
                Some(task_id),
                Some(runtime.lock().await.tasks[i].attempt),
                json!({
                    "completedSamples": completed,
                    "totalSamples": total,
                    "progress": completed as f64 / total as f64 * 100.0,
                    "overallCompletedSamples": overall_done,
                    "overallTotalSamples": runtime.lock().await.request.parameters.samples,
                    "overallProgress": overall * 100.0,
                }),
            )
            .await;
    }
}

/// Handle a Job that reached Succeeded: read the pod log, parse and
/// validate the RESULT, accept it or fail the task with the real reason.
async fn handle_succeeded_task(
    ctx: &Arc<MonitorCtx>,
    runtime: &Arc<Mutex<JobRuntime>>,
    i: usize,
    spec: &JobTaskSpec,
) {
    let job_id = runtime.lock().await.job_id;
    let k8s_name = runtime.lock().await.tasks[i].k8s_name.clone();
    let attempt = runtime.lock().await.tasks[i].attempt;
    let pods = match ctx.kube.list_pods(&format!("job-name={k8s_name}")).await {
        Ok(p) => p,
        Err(e) => {
            mark_task_failed(ctx, runtime, i, format!("list pods failed: {e}")).await;
            return;
        }
    };
    let succeeded = pods.iter().find(|p| {
        p.status
            .as_ref()
            .and_then(|s| s.phase.as_deref())
            .map(|ph| ph == "Succeeded")
            .unwrap_or(false)
    });
    let Some(pod) = succeeded else {
        mark_task_failed(
            ctx,
            runtime,
            i,
            "job succeeded but no succeeded pod found".to_string(),
        )
        .await;
        return;
    };
    let pod_name = match pod.metadata.name.as_deref() {
        Some(n) => n.to_string(),
        None => {
            mark_task_failed(ctx, runtime, i, "succeeded pod has no name".to_string()).await;
            return;
        }
    };
    let log = match ctx.kube.read_pod_log(&pod_name).await {
        Ok(l) => l,
        Err(e) => {
            mark_task_failed(ctx, runtime, i, format!("read pod log failed: {e}")).await;
            return;
        }
    };
    let result = match extract_result_from_log(&log) {
        Ok(r) => r,
        Err(e) => {
            mark_task_failed(
                ctx,
                runtime,
                i,
                format!("malformed or missing result: {e}"),
            )
            .await;
            return;
        }
    };
    if let Err(e) = result.validate_for(job_id, spec) {
        mark_task_failed(ctx, runtime, i, format!("invalid result: {e}")).await;
        return;
    }
    // Accept (first valid result wins; duplicates are ignored by the
    // aggregator and counted).
    let accepted = {
        let mut rt = runtime.lock().await;
        let ok = rt.aggregator.accept(spec, &result, attempt);
        if ok {
            rt.tasks[i].phase = TaskPhase::Succeeded;
            rt.tasks[i].completed_samples = spec.samples;
        }
        ok
    };
    if !accepted {
        warn!(job_id = %job_id, task = i, "duplicate RESULT ignored");
    }
    let task_id = spec.task_id;
    ctx.publisher
        .publish_best_effort(
            "TASK_COMPLETED",
            job_id,
            Some(task_id),
            Some(attempt),
            json!({
                "samples": result.samples,
                "hits": result.hits,
                "estimatedPi": result.estimated_pi,
                "computeDurationMs": result.compute_duration_ms,
            }),
        )
        .await;
}

/// Prefer the pod's own termination message over the Job condition.
async fn detailed_failure_reason(ctx: &Arc<MonitorCtx>, k8s_name: &str) -> Option<String> {
    let pods = ctx.kube.list_pods(&format!("job-name={k8s_name}")).await.ok()?;
    for pod in &pods {
        if let Some(reason) = pod_failure_reason(pod) {
            return Some(reason);
        }
    }
    None
}

/// Mark one task failed and publish TASK_FAILED + an alert.
async fn mark_task_failed(
    ctx: &Arc<MonitorCtx>,
    runtime: &Arc<Mutex<JobRuntime>>,
    i: usize,
    reason: String,
) {
    let job_id = runtime.lock().await.job_id;
    let (task_id, attempt) = {
        let mut rt = runtime.lock().await;
        rt.tasks[i].phase = TaskPhase::Failed;
        rt.tasks[i].failure_reason = Some(reason.clone());
        rt.failure_count += 1;
        (rt.tasks[i].spec.task_id, rt.tasks[i].attempt)
    };
    ctx.publisher
        .publish_best_effort(
            "TASK_FAILED",
            job_id,
            Some(task_id),
            Some(attempt),
            json!({ "reason": reason }),
        )
        .await;
    ctx.publisher
        .publish_best_effort(
            "ALERT_CREATED",
            job_id,
            Some(task_id),
            Some(attempt),
            json!({ "severity": "error", "message": format!("task {i} failed: {reason}") }),
        )
        .await;
}

/// Publish JOB_FAILED and mark the job terminal.
async fn fail_job(ctx: &Arc<MonitorCtx>, runtime: &Arc<Mutex<JobRuntime>>, reason: String) {
    let job_id = runtime.lock().await.job_id;
    ctx.publisher
        .publish_best_effort(
            "JOB_FAILED",
            job_id,
            None,
            None,
            json!({ "reason": reason }),
        )
        .await;
    let mut rt = runtime.lock().await;
    rt.phase = JobPhase::Terminal(TerminalOutcome::Failed(reason));
}

/// Delete the job's worker Jobs and publish JOB_CANCELLED.
async fn cancel_job(ctx: &Arc<MonitorCtx>, runtime: &Arc<Mutex<JobRuntime>>) -> TerminalOutcome {
    let job_id = runtime.lock().await.job_id;
    info!(job_id = %job_id, "cancelling job: deleting worker Jobs");
    if ctx.kube.available {
        if let Err(e) = ctx.kube.delete_jobs_for_job(job_id).await {
            warn!(job_id = %job_id, "delete worker Jobs failed: {e}");
        }
    }
    ctx.publisher
        .publish_best_effort(
            "JOB_CANCELLED",
            job_id,
            None,
            None,
            json!({ "reason": "cancel requested" }),
        )
        .await;
    {
        let mut rt = runtime.lock().await;
        for task in rt.tasks.iter_mut() {
            if matches!(task.phase, TaskPhase::Pending | TaskPhase::Submitted | TaskPhase::Running) {
                task.phase = TaskPhase::Cancelled;
            }
        }
        rt.phase = JobPhase::Terminal(TerminalOutcome::Cancelled);
    }
    TerminalOutcome::Cancelled
}

/// Aggregate accepted results and publish the terminal event.
async fn finish_aggregation(
    ctx: &Arc<MonitorCtx>,
    runtime: &Arc<Mutex<JobRuntime>>,
) -> TerminalOutcome {
    let job_id = runtime.lock().await.job_id;
    {
        let mut rt = runtime.lock().await;
        rt.phase = JobPhase::Aggregating;
    }
    let _ = ctx
        .publisher
        .publish("JOB_AGGREGATING", job_id, None, None, json!({}))
        .await;
    let outcome = {
        let rt = runtime.lock().await;
        let threads = rt.request.execution.threads_per_worker;
        let elapsed_ms = rt.started_at.elapsed().as_millis() as u64;
        let failure_count = rt.failure_count;
        let retry_count = rt.retry_count;
        let duplicates_ignored = rt.aggregator.duplicates_ignored();
        let tasks = rt.request.tasks.clone();
        match rt
            .aggregator
            .aggregate(&tasks, threads, elapsed_ms, failure_count, retry_count)
        {
            Ok(result) => {
                info!(
                    job_id = %job_id,
                    estimated_pi = result.estimated_pi,
                    total_samples = result.total_samples,
                    duplicates_ignored,
                    "aggregated job result"
                );
                let payload = json!({
                    "estimatedPi": result.estimated_pi,
                    "absoluteError": result.absolute_error,
                    "totalSamples": result.total_samples,
                    "totalHits": result.total_hits,
                    "workers": result.workers,
                    "threadsPerWorker": result.threads_per_worker,
                    "computeDurationMs": result.compute_duration_ms,
                    "endToEndDurationMs": result.end_to_end_duration_ms,
                    "failureCount": result.failure_count,
                    "retryCount": result.retry_count,
                    "taskResults": result.task_results.iter().map(|t| json!({
                        "taskId": t.task_id,
                        "partitionIndex": t.partition_index,
                        "samples": t.samples,
                        "hits": t.hits,
                        "estimatedPi": t.estimated_pi,
                        "computeDurationMs": t.compute_duration_ms,
                        "attempt": t.attempt,
                    })).collect::<Vec<_>>(),
                });
                Some(payload)
            }
            Err(e) => {
                drop(rt);
                let outcome = TerminalOutcome::Failed(format!("aggregation failed: {e}"));
                fail_job(ctx, runtime, format!("aggregation failed: {e}")).await;
                return outcome;
            }
        }
    };
    let payload = outcome.unwrap();
    ctx.publisher
        .publish_best_effort("JOB_COMPLETED", job_id, None, None, payload)
        .await;
    {
        let mut rt = runtime.lock().await;
        rt.phase = JobPhase::Terminal(TerminalOutcome::Completed);
    }
    TerminalOutcome::Completed
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOB: &str = "99999999-9999-4999-8999-999999999999";
    const TASK: &str = "11111111-1111-4111-8111-111111111111";

    fn log_with_result(hits: u64, samples: u64, pi: f64) -> String {
        format!(
            "{{\"type\":\"CONFIG\",\"jobId\":\"{JOB}\",\"taskId\":\"{TASK}\",\"samples\":{samples},\"seed\":42,\"partitionIndex\":0,\"threads\":2,\"mode\":\"DISTRIBUTED\"}}\n\
             {{\"type\":\"PROGRESS\",\"jobId\":\"{JOB}\",\"taskId\":\"{TASK}\",\"completedSamples\":500000,\"totalSamples\":1000000}}\n\
             {{\"type\":\"RESULT\",\"jobId\":\"{JOB}\",\"taskId\":\"{TASK}\",\"samples\":{samples},\"hits\":{hits},\"estimatedPi\":{pi},\"absoluteError\":0.0,\"computeDurationMs\":125,\"mode\":\"DISTRIBUTED\",\"workerId\":\"w-1\"}}"
        )
    }

    #[test]
    fn extracts_result_from_realistic_log() {
        let log = log_with_result(785_398, 1_000_000, 3.141592);
        let result = extract_result_from_log(&log).unwrap();
        assert_eq!(result.samples, 1_000_000);
        assert_eq!(result.hits, 785_398);
        assert_eq!(result.compute_duration_ms, 125);
    }

    #[test]
    fn malformed_progress_line_does_not_kill_a_valid_result() {
        let mut log = log_with_result(785_398, 1_000_000, 3.141592);
        log = log.replace(
            "{\"type\":\"PROGRESS\"",
            "{\"type\":\"PROGRESS\", \"broken\": ",
        );
        // The first line is now malformed JSON, but the RESULT is intact.
        let result = extract_result_from_log(&log).unwrap();
        assert_eq!(result.hits, 785_398);
    }

    #[test]
    fn missing_result_is_an_error_carrying_the_malformed_reason() {
        let log = "{\"type\":\"CONFIG\",\"jobId\":\"99999999-9999-4999-8999-999999999999\",\"taskId\":\"11111111-1111-4111-8111-111111111111\",\"samples\":100,\"seed\":1,\"partitionIndex\":0,\"threads\":1,\"mode\":\"SEQUENTIAL\"}\nnot json at all\n";
        let err = extract_result_from_log(log).unwrap_err();
        assert!(err.contains("malformed worker log line"), "{err}");

        let empty = "{\"type\":\"CONFIG\",\"jobId\":\"99999999-9999-4999-8999-999999999999\",\"taskId\":\"11111111-1111-4111-8111-111111111111\",\"samples\":100,\"seed\":1,\"partitionIndex\":0,\"threads\":1,\"mode\":\"SEQUENTIAL\"}\n";
        assert_eq!(
            extract_result_from_log(empty).unwrap_err(),
            "no RESULT record in pod log"
        );
    }

    #[test]
    fn first_result_wins_when_a_log_has_two() {
        let one = log_with_result(785_398, 1_000_000, 3.141592);
        let two = log_with_result(100, 1_000_000, 0.0004);
        let combined = format!("{one}\n{two}");
        let result = extract_result_from_log(&combined).unwrap();
        assert_eq!(result.hits, 785_398);
    }
}
