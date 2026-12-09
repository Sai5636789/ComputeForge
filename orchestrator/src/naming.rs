//! Deterministic Kubernetes resource naming.
//!
//! One Job per logical task, with a name derived only from the job UUID
//! and the partition index. Re-delivery of the same job request therefore
//! resolves to the same Job names, which is what makes duplicate handling
//! safe: creating a Job that already exists is a no-op, never a second
//! logical workload.

use std::collections::BTreeMap;
use uuid::Uuid;

use crate::contracts::JobTaskSpec;

/// Prefix for every worker Job name.
pub const JOB_NAME_PREFIX: &str = "cf";

/// Build the Kubernetes Job name for one task.
///
/// Format: `cf-<first-8-hex-of-job-uuid>-t<partition-index>`.
/// Always ≤ 63 characters, lowercase alphanumerics and dashes only.
pub fn worker_job_name(job_id: Uuid, partition_index: usize) -> String {
    let hex: String = job_id.as_simple().to_string();
    format!("{JOB_NAME_PREFIX}-{}-t{partition_index}", &hex[..8])
}

/// Validate that a name is a legal Kubernetes resource name.
pub fn is_valid_k8s_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// Labels applied to every worker Job and its pod template, so Jobs can
/// be found, grouped, and deleted by workload without trusting input.
pub fn worker_job_labels(job_id: Uuid, task: &JobTaskSpec, algorithm: &str, mode: &str) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    labels.insert(
        "app.kubernetes.io/part-of".to_string(),
        "computeforge".to_string(),
    );
    labels.insert(
        "app.kubernetes.io/component".to_string(),
        "worker".to_string(),
    );
    labels.insert("computeforge.io/algorithm".to_string(), algorithm.to_lowercase().replace('_', "-"));
    labels.insert("computeforge.io/mode".to_string(), mode.to_string());
    labels.insert("computeforge.io/job-id".to_string(), job_id.to_string());
    labels.insert("computeforge.io/task-id".to_string(), task.task_id.to_string());
    labels.insert(
        "computeforge.io/partition".to_string(),
        task.partition_index.to_string(),
    );
    labels
}

/// Label selector matching every worker Job of one job.
pub fn job_label_selector(job_id: Uuid) -> String {
    format!("computeforge.io/job-id={job_id}")
}

/// Label selector matching every worker Job of the platform.
pub fn all_workers_label_selector() -> &'static str {
    "app.kubernetes.io/part-of=computeforge,app.kubernetes.io/component=worker"
}

/// Annotation carrying the full task spec as JSON, so a restarted
/// orchestrator can rebuild runtime state from the Jobs it finds in the
/// cluster without asking Django or NATS.
pub const TASK_SPEC_ANNOTATION: &str = "computeforge.io/task-spec";

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> JobTaskSpec {
        JobTaskSpec {
            task_id: Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap(),
            partition_index: 2,
            samples: 100,
            seed: 44,
        }
    }

    #[test]
    fn names_are_deterministic_and_valid() {
        let job = Uuid::parse_str("99999999-9999-4999-8999-999999999999").unwrap();
        let a = worker_job_name(job, 0);
        let b = worker_job_name(job, 0);
        assert_eq!(a, b);
        assert_eq!(a, "cf-99999999-t0");
        assert!(is_valid_k8s_name(&a));
        assert!(is_valid_k8s_name(&worker_job_name(job, 15)));
        // Different partitions and jobs never collide.
        assert_ne!(worker_job_name(job, 0), worker_job_name(job, 1));
        assert_ne!(
            worker_job_name(job, 0),
            worker_job_name(Uuid::parse_str("88888888-8888-4888-8888-888888888888").unwrap(), 0)
        );
    }

    #[test]
    fn name_validation_rejects_bad_names() {
        assert!(!is_valid_k8s_name(""));
        assert!(!is_valid_k8s_name("UPPER"));
        assert!(!is_valid_k8s_name("-leading"));
        assert!(!is_valid_k8s_name("trailing-"));
        assert!(!is_valid_k8s_name("has_underscore"));
        assert!(!is_valid_k8s_name(&"a".repeat(64)));
        assert!(is_valid_k8s_name(&"a".repeat(63)));
    }

    #[test]
    fn labels_carry_full_identity() {
        let job = Uuid::parse_str("99999999-9999-4999-8999-999999999999").unwrap();
        let labels = worker_job_labels(job, &task(), "MONTE_CARLO_PI", "DISTRIBUTED");
        assert_eq!(labels["computeforge.io/job-id"], job.to_string());
        assert_eq!(
            labels["computeforge.io/task-id"],
            "11111111-1111-4111-8111-111111111111"
        );
        assert_eq!(labels["computeforge.io/partition"], "2");
        assert_eq!(labels["computeforge.io/algorithm"], "monte-carlo-pi");
        assert_eq!(labels["computeforge.io/mode"], "DISTRIBUTED");
    }
}
