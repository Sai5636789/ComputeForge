//! Kubernetes Job provisioning and monitoring primitives.
//!
//! One Kubernetes Job per logical task, built deterministically from the
//! validated job request — never from raw user input. The only
//! authoritative retry mechanism is the Job's own `backoffLimit`
//! (Kubernetes retries failed pods); Rust monitors and reconciles, it
//! does not run a second retry loop. Live cluster verification needs a
//! cluster: `KubeHandle::probe` reports availability, and every method
//! fails cleanly with `kubernetes_unavailable` when there is none, so a
//! missing cluster is a recorded failure reason, never a silent stall.

use std::collections::BTreeMap;
use std::time::Duration;

use k8s_openapi::api::batch::v1::{Job, JobSpec, JobStatus};
use k8s_openapi::api::core::v1::{
    Capabilities, Container, Pod, PodSecurityContext, PodSpec, PodTemplateSpec,
    ResourceRequirements, SeccompProfile, SecurityContext,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{DeleteParams, ListParams, LogParams, PostParams};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use uuid::Uuid;

use crate::contracts::{JobRequest, JobTaskSpec};
use crate::naming::{
    all_workers_label_selector, is_valid_k8s_name, job_label_selector, worker_job_labels,
    worker_job_name, TASK_SPEC_ANNOTATION,
};

/// Per-task data persisted on the Job as an annotation, so a restarted
/// orchestrator can rebuild runtime state from the cluster alone.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskAnnotation {
    pub job_id: Uuid,
    pub task_id: Uuid,
    pub partition_index: usize,
    pub samples: u64,
    pub seed: u64,
    pub threads_per_worker: u32,
    pub mode: String,
    pub algorithm: String,
    pub cpu_request_millicores: u32,
    pub cpu_limit_millicores: u32,
    pub memory_request_mib: u32,
    pub memory_limit_mib: u32,
    pub max_retries: u32,
    pub timeout_seconds: u64,
}

/// Build the Kubernetes Job for one task. Pure function: fully testable
/// without a cluster. The Job is a faithful rendering of the Day 2
/// example manifests (`infrastructure/kubernetes/jobs/`).
pub fn build_worker_job(
    request: &JobRequest,
    task: &JobTaskSpec,
    job_id: Uuid,
    namespace: &str,
    image: &str,
) -> Result<Job, String> {
    let name = worker_job_name(job_id, task.partition_index);
    if !is_valid_k8s_name(&name) {
        return Err(format!("generated Job name {name} is not a valid Kubernetes name"));
    }
    let labels = worker_job_labels(job_id, task, &request.algorithm, &request.execution.mode);
    let annotation = TaskAnnotation {
        job_id,
        task_id: task.task_id,
        partition_index: task.partition_index,
        samples: task.samples,
        seed: task.seed,
        threads_per_worker: request.execution.threads_per_worker,
        mode: request.execution.mode.clone(),
        algorithm: request.algorithm.clone(),
        cpu_request_millicores: request.cpu_request_millicores(),
        cpu_limit_millicores: request.cpu_limit_millicores(),
        memory_request_mib: request.memory_request_mib(),
        memory_limit_mib: request.memory_limit_mib(),
        max_retries: request.max_retries(),
        timeout_seconds: request.timeout_seconds(),
    };
    let annotation_json =
        serde_json::to_string(&annotation).map_err(|e| format!("annotation serialize: {e}"))?;
    let mut annotations = BTreeMap::new();
    annotations.insert(TASK_SPEC_ANNOTATION.to_string(), annotation_json);

    let mut requests = BTreeMap::new();
    requests.insert(
        "cpu".to_string(),
        Quantity(format!("{}m", request.cpu_request_millicores())),
    );
    requests.insert(
        "memory".to_string(),
        Quantity(format!("{}Mi", request.memory_request_mib())),
    );
    let mut limits = BTreeMap::new();
    limits.insert(
        "cpu".to_string(),
        Quantity(format!("{}m", request.cpu_limit_millicores())),
    );
    limits.insert(
        "memory".to_string(),
        Quantity(format!("{}Mi", request.memory_limit_mib())),
    );

    let container = Container {
        name: "worker".to_string(),
        image: Some(image.to_string()),
        image_pull_policy: Some("IfNotPresent".to_string()),
        args: Some(vec![
            "--job-id".to_string(),
            job_id.to_string(),
            "--task-id".to_string(),
            task.task_id.to_string(),
            "--samples".to_string(),
            task.samples.to_string(),
            "--seed".to_string(),
            task.seed.to_string(),
            "--partition-index".to_string(),
            task.partition_index.to_string(),
            "--threads".to_string(),
            request.execution.threads_per_worker.to_string(),
            "--mode".to_string(),
            request.execution.mode.clone(),
        ]),
        resources: Some(ResourceRequirements {
            requests: Some(requests),
            limits: Some(limits),
            ..Default::default()
        }),
        security_context: Some(SecurityContext {
            allow_privilege_escalation: Some(false),
            read_only_root_filesystem: Some(true),
            capabilities: Some(Capabilities {
                drop: Some(vec!["ALL".to_string()]),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    };

    let pod_spec = PodSpec {
        containers: vec![container],
        restart_policy: Some("Never".to_string()),
        security_context: Some(PodSecurityContext {
            run_as_non_root: Some(true),
            seccomp_profile: Some(SeccompProfile {
                type_: "RuntimeDefault".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    };

    Ok(Job {
        metadata: ObjectMeta {
            name: Some(name),
            namespace: Some(namespace.to_string()),
            labels: Some(labels.clone()),
            annotations: Some(annotations),
            ..Default::default()
        },
        spec: Some(JobSpec {
            // Finished worker Jobs are garbage-collected by the cluster
            // one hour after they finish. The monitor polls every 2s and
            // reads the RESULT from pod logs within seconds of success,
            // so 3600s can never delete a Job whose result is unread.
            // Without this, completed Jobs accumulate in the worker
            // namespace forever (resource leak).
            ttl_seconds_after_finished: Some(3600),
            backoff_limit: Some(request.max_retries() as i32),
            active_deadline_seconds: Some(request.timeout_seconds() as i64),
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(labels),
                    ..Default::default()
                }),
                spec: Some(pod_spec),
            },
            ..Default::default()
        }),
        ..Default::default()
    })
}

/// Outcome of one Kubernetes Job, as the orchestrator interprets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    /// Still active (or not yet observed).
    Running,
    /// At least one pod completed successfully.
    Succeeded,
    /// Backoff exhausted or otherwise failed. Carries the real reason.
    Failed { reason: String },
    /// The Job hit its active deadline.
    DeadlineExceeded,
}

/// Interpret a Job's status. Pure function — no cluster needed.
pub fn interpret_job_status(job: &Job) -> JobOutcome {
    let status: &JobStatus = match job.status.as_ref() {
        Some(s) => s,
        None => return JobOutcome::Running,
    };
    if status.succeeded.unwrap_or(0) >= 1 {
        return JobOutcome::Succeeded;
    }
    if let Some(conditions) = &status.conditions {
        for cond in conditions.iter() {
            if cond.type_ == "Failed" && cond.status == "True" {
                let reason = cond.reason.clone().unwrap_or_default();
                if reason == "DeadlineExceeded" {
                    return JobOutcome::DeadlineExceeded;
                }
                let message = cond.message.clone().unwrap_or_default();
                let detail = if message.is_empty() {
                    reason.clone()
                } else {
                    format!("{reason}: {message}")
                };
                return JobOutcome::Failed {
                    reason: if detail.is_empty() {
                        "job failed".to_string()
                    } else {
                        detail
                    },
                };
            }
        }
    }
    // A failed pod count without a terminal Failed condition means the
    // Job is still retrying under its backoffLimit — NOT terminal yet.
    // (The monitor reports this as TASK_RETRYING via failed_pod_count.)
    JobOutcome::Running
}

/// Number of failed pods so far (drives TASK_RETRYING detection).
pub fn failed_pod_count(job: &Job) -> i32 {
    job.status
        .as_ref()
        .and_then(|s| s.failed)
        .unwrap_or(0)
}

/// Extract a human-readable failure reason from a pod's terminated
/// container state, if it has one.
pub fn pod_failure_reason(pod: &Pod) -> Option<String> {
    let statuses = pod.status.as_ref()?.container_statuses.as_ref()?;
    for cs in statuses {
        if let Some(state) = &cs.state {
            if let Some(term) = &state.terminated {
                if term.exit_code != 0 {
                    let reason = term.reason.clone().unwrap_or_else(|| "exited".to_string());
                    let message = term.message.clone().unwrap_or_default();
                    return Some(if message.is_empty() {
                        format!("container {} exited {} ({})", cs.name, term.exit_code, reason)
                    } else {
                        format!(
                            "container {} exited {} ({}): {}",
                            cs.name, term.exit_code, reason, message
                        )
                    });
                }
            }
        }
    }
    None
}

/// Handle to the cluster, or an honest "unavailable" when there is none.
pub struct KubeHandle {
    client: Option<Client>,
    pub available: bool,
    pub unavailable_reason: Option<String>,
    namespace: String,
}

impl KubeHandle {
    /// Probe for a reachable cluster. Never panics; a missing cluster is
    /// a normal state in this VM and is reported, not hidden.
    pub async fn probe(namespace: String) -> Self {
        match Client::try_default().await {
            Ok(client) => {
                let namespaces: Api<k8s_openapi::api::core::v1::Namespace> = Api::all(client.clone());
                let probe = tokio::time::timeout(
                    Duration::from_secs(5),
                    namespaces.list(&ListParams::default().limit(1)),
                )
                .await;
                match probe {
                    Ok(Ok(_)) => {
                        info!("kubernetes cluster reachable");
                        Self {
                            client: Some(client),
                            available: true,
                            unavailable_reason: None,
                            namespace,
                        }
                    }
                    Ok(Err(e)) => {
                        warn!("kubernetes API unreachable: {e}");
                        Self {
                            client: None,
                            available: false,
                            unavailable_reason: Some(format!("kubernetes API error: {e}")),
                            namespace,
                        }
                    }
                    Err(_) => {
                        warn!("kubernetes API probe timed out");
                        Self {
                            client: None,
                            available: false,
                            unavailable_reason: Some(
                                "kubernetes API probe timed out after 5s".to_string(),
                            ),
                            namespace,
                        }
                    }
                }
            }
            Err(e) => {
                warn!("no kubernetes configuration available: {e}");
                Self {
                    client: None,
                    available: false,
                    unavailable_reason: Some(format!("no kubernetes configuration: {e}")),
                    namespace,
                }
            }
        }
    }

    fn client(&self) -> anyhow::Result<Client> {
        self.client.clone().ok_or_else(|| {
            anyhow::anyhow!(
                "kubernetes_unavailable: {}",
                self.unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "no cluster".to_string())
            )
        })
    }

    pub async fn create_job(&self, job: &Job) -> anyhow::Result<Job> {
        let client = self.client()?;
        let api: Api<Job> = Api::namespaced(client, &self.namespace);
        Ok(api.create(&PostParams::default(), job).await?)
    }

    pub async fn get_job(&self, name: &str) -> anyhow::Result<Option<Job>> {
        let client = self.client()?;
        let api: Api<Job> = Api::namespaced(client, &self.namespace);
        match api.get(name).await {
            Ok(job) => Ok(Some(job)),
            Err(kube::Error::Api(e)) if e.code == 404 => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn list_jobs(&self, label_selector: &str) -> anyhow::Result<Vec<Job>> {
        let client = self.client()?;
        let api: Api<Job> = Api::namespaced(client, &self.namespace);
        let lp = ListParams::default().labels(label_selector);
        Ok(api.list(&lp).await?.items)
    }

    /// List every worker Job in the namespace (startup reconciliation).
    pub async fn list_all_worker_jobs(&self) -> anyhow::Result<Vec<Job>> {
        self.list_jobs(all_workers_label_selector()).await
    }

    /// Delete every worker Job of one job, by label. Deleting the Job
    /// deletes its pods (foreground deletion is the default for Jobs
    /// via the API when no propagation policy is given; the Job
    /// controller removes owned pods).
    pub async fn delete_jobs_for_job(&self, job_id: Uuid) -> anyhow::Result<()> {
        let client = self.client()?;
        let api: Api<Job> = Api::namespaced(client, &self.namespace);
        let lp = ListParams::default().labels(&job_label_selector(job_id));
        api.delete_collection(&DeleteParams::default(), &lp).await?;
        Ok(())
    }

    pub async fn list_pods(&self, label_selector: &str) -> anyhow::Result<Vec<Pod>> {
        let client = self.client()?;
        let api: Api<Pod> = Api::namespaced(client, &self.namespace);
        let lp = ListParams::default().labels(label_selector);
        Ok(api.list(&lp).await?.items)
    }

    /// Read the full log of one pod. Returns the raw log text.
    pub async fn read_pod_log(&self, pod_name: &str) -> anyhow::Result<String> {
        let client = self.client()?;
        let api: Api<Pod> = Api::namespaced(client, &self.namespace);
        Ok(api.logs(pod_name, &LogParams::default()).await?)
    }
}

/// Rebuild per-job task state from the Jobs found in the cluster, for
/// startup reconciliation. Returns (job_id, task annotation, job name)
/// triples, grouped by job id in first-seen order.
pub fn group_jobs_for_reconciliation(
    jobs: &[Job],
) -> Vec<(Uuid, Vec<(TaskAnnotation, String)>)> {
    let mut grouped: Vec<(Uuid, Vec<(TaskAnnotation, String)>)> = Vec::new();
    for job in jobs {
        let meta = &job.metadata;
        let Some(annotations) = &meta.annotations else {
            continue;
        };
        let Some(spec_json) = annotations.get(TASK_SPEC_ANNOTATION) else {
            continue;
        };
        let Ok(spec) = serde_json::from_str::<TaskAnnotation>(spec_json) else {
            continue;
        };
        let name = meta.name.clone().unwrap_or_default();
        match grouped.iter_mut().find(|(id, _)| *id == spec.job_id) {
            Some((_, tasks)) => tasks.push((spec, name)),
            None => grouped.push((spec.job_id, vec![(spec, name)])),
        }
    }
    for (_, tasks) in grouped.iter_mut() {
        tasks.sort_by_key(|(spec, _)| spec.partition_index);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{ExecutionConfig, JobParameters, JobRequest};
    use k8s_openapi::api::batch::v1::JobCondition;
    use serde_json::json;

    fn request() -> (JobRequest, Uuid) {
        let job_id = Uuid::parse_str("99999999-9999-4999-8999-999999999999").unwrap();
        let req: JobRequest = serde_json::from_value(json!({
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
        .unwrap();
        (req, job_id)
    }

    #[test]
    fn job_spec_matches_the_example_manifest_shape() {
        let (req, job_id) = request();
        let job = build_worker_job(&req, &req.tasks[0], job_id, "computeforge-workers", "computeforge/worker:latest").unwrap();
        let meta = job.metadata;
        assert_eq!(meta.name.as_deref(), Some("cf-99999999-t0"));
        assert_eq!(meta.namespace.as_deref(), Some("computeforge-workers"));
        let labels = meta.labels.unwrap();
        assert_eq!(labels["computeforge.io/job-id"], job_id.to_string());
        assert_eq!(labels["computeforge.io/task-id"], "11111111-1111-4111-8111-111111111111");
        // Annotation round-trips the task spec.
        let ann = meta.annotations.unwrap();
        let spec: TaskAnnotation =
            serde_json::from_str(&ann[TASK_SPEC_ANNOTATION]).unwrap();
        assert_eq!(spec.samples, 2_500_001);
        assert_eq!(spec.seed, 42);
        assert_eq!(spec.max_retries, 2);
        assert_eq!(spec.timeout_seconds, 300);

        let spec = job.spec.unwrap();
        assert_eq!(spec.backoff_limit, Some(2));
        assert_eq!(spec.active_deadline_seconds, Some(300));
        assert_eq!(spec.ttl_seconds_after_finished, Some(3600));
        let template = spec.template;
        let pod_spec = template.spec.unwrap();
        assert_eq!(pod_spec.restart_policy.as_deref(), Some("Never"));
        assert_eq!(pod_spec.security_context.unwrap().run_as_non_root, Some(true));
        let container = &pod_spec.containers[0];
        assert_eq!(container.name, "worker");
        assert_eq!(container.image.as_deref(), Some("computeforge/worker:latest"));
        let args = container.args.as_ref().unwrap();
        assert_eq!(args[0], "--job-id");
        assert_eq!(args[1], job_id.to_string());
        assert_eq!(args[5], "2500001"); // --samples value
        assert_eq!(args[7], "42"); // --seed value
        assert_eq!(args[13], "DISTRIBUTED"); // --mode value
        let resources = container.resources.as_ref().unwrap();
        let requests = resources.requests.as_ref().unwrap();
        assert_eq!(requests["cpu"].0, "250m");
        assert_eq!(requests["memory"].0, "64Mi");
        let limits = resources.limits.as_ref().unwrap();
        assert_eq!(limits["cpu"].0, "1000m");
        assert_eq!(limits["memory"].0, "256Mi");
        let sc = container.security_context.as_ref().unwrap();
        assert_eq!(sc.allow_privilege_escalation, Some(false));
        assert_eq!(sc.read_only_root_filesystem, Some(true));
    }

    #[test]
    fn job_status_interpretation() {
        let mut job = Job::default();
        assert_eq!(interpret_job_status(&job), JobOutcome::Running);

        job.status = Some(JobStatus {
            succeeded: Some(1),
            ..Default::default()
        });
        assert_eq!(interpret_job_status(&job), JobOutcome::Succeeded);

        job.status = Some(JobStatus {
            failed: Some(3),
            conditions: Some(vec![JobCondition {
                type_: "Failed".to_string(),
                status: "True".to_string(),
                reason: Some("BackoffLimitExceeded".to_string()),
                message: Some("Job has reached the specified backoff limit".to_string()),
                ..Default::default()
            }]),
            ..Default::default()
        });
        assert_eq!(
            interpret_job_status(&job),
            JobOutcome::Failed {
                reason: "BackoffLimitExceeded: Job has reached the specified backoff limit"
                    .to_string()
            }
        );

        // Failed pods WITHOUT a terminal Failed condition: the Job is
        // still retrying under backoffLimit, not terminal.
        job.status = Some(JobStatus {
            failed: Some(1),
            conditions: None,
            ..Default::default()
        });
        assert_eq!(interpret_job_status(&job), JobOutcome::Running);
        assert_eq!(failed_pod_count(&job), 1);

        job.status = Some(JobStatus {
            conditions: Some(vec![JobCondition {
                type_: "Failed".to_string(),
                status: "True".to_string(),
                reason: Some("DeadlineExceeded".to_string()),
                message: None,
                ..Default::default()
            }]),
            ..Default::default()
        });
        assert_eq!(interpret_job_status(&job), JobOutcome::DeadlineExceeded);
    }

    #[test]
    fn pod_failure_reason_extraction() {
        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "p-1"},
            "status": {
                "phase": "Failed",
                "containerStatuses": [{
                    "name": "worker",
                    "state": {"terminated": {"exitCode": 2, "reason": "Error", "message": "error: samples must be positive"}},
                    "ready": false,
                    "restartCount": 0,
                    "image": "computeforge/worker:latest",
                    "imageID": "x"
                }]
            }
        }))
        .unwrap();
        assert_eq!(
            pod_failure_reason(&pod).unwrap(),
            "container worker exited 2 (Error): error: samples must be positive"
        );

        let ok_pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "p-2"},
            "status": {
                "phase": "Succeeded",
                "containerStatuses": [{
                    "name": "worker",
                    "state": {"terminated": {"exitCode": 0, "reason": "Completed"}},
                    "ready": false,
                    "restartCount": 0,
                    "image": "computeforge/worker:latest",
                    "imageID": "x"
                }]
            }
        }))
        .unwrap();
        assert_eq!(pod_failure_reason(&ok_pod), None);
    }

    #[test]
    fn reconciliation_grouping() {
        let (req, job_id) = request();
        let j0 = build_worker_job(&req, &req.tasks[0], job_id, "computeforge-workers", "img").unwrap();
        let j2 = build_worker_job(&req, &req.tasks[2], job_id, "computeforge-workers", "img").unwrap();
        let other_id = Uuid::parse_str("88888888-8888-4888-8888-888888888888").unwrap();
        let mut req2 = req.clone();
        req2.tasks = vec![JobTaskSpec {
            task_id: Uuid::parse_str("55555555-5555-4555-8555-555555555555").unwrap(),
            partition_index: 0,
            samples: 10,
            seed: 7,
        }];
        let j_other = build_worker_job(&req2, &req2.tasks[0], other_id, "computeforge-workers", "img").unwrap();
        let grouped = group_jobs_for_reconciliation(&[j2, j_other, j0]);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].0, job_id);
        assert_eq!(grouped[0].1.len(), 2);
        assert_eq!(grouped[0].1[0].0.partition_index, 0); // sorted by partition
        assert_eq!(grouped[0].1[1].0.partition_index, 2);
        assert_eq!(grouped[1].0, other_id);
    }

    #[test]
    fn unused_imports_are_real() {
        // Keeps the compiler honest about the types used in this module.
        let _ = JobParameters { samples: 1, seed: 0 };
        let _ = ExecutionConfig {
            mode: "DISTRIBUTED".to_string(),
            workers: 1,
            threads_per_worker: 1,
            cpu_request_millicores: None,
            cpu_limit_millicores: None,
            memory_request_mib: None,
            memory_limit_mib: None,
            max_retries: None,
            timeout_seconds: None,
        };
    }
}
