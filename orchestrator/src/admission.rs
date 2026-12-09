//! Lightweight resource-aware admission.
//!
//! A FIFO queue with hard budgets: maximum concurrent jobs, maximum
//! active worker pods, maximum requested CPU, maximum requested memory,
//! and a per-job worker cap. This is application-level admission only —
//! it does NOT replace Kubernetes scheduling. The cluster still decides
//! pod placement; these budgets keep the orchestrator from flooding a
//! small single-node cluster with more work than it can hold.

use std::collections::VecDeque;

/// One unit of demand a job places on the cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobDemand {
    /// Number of worker pods the job needs.
    pub pods: usize,
    /// Total CPU requested by all its workers, in millicores.
    pub cpu_millicores: u64,
    /// Total memory requested by all its workers, in MiB.
    pub memory_mib: u64,
}

/// Configured admission budgets.
#[derive(Debug, Clone)]
pub struct AdmissionLimits {
    pub max_concurrent_jobs: usize,
    pub max_active_pods: usize,
    pub max_cpu_millicores: u64,
    pub max_memory_mib: u64,
    pub max_workers_per_job: usize,
}

impl Default for AdmissionLimits {
    fn default() -> Self {
        Self {
            max_concurrent_jobs: 4,
            max_active_pods: 16,
            max_cpu_millicores: 8000,
            max_memory_mib: 8192,
            max_workers_per_job: 16,
        }
    }
}

/// Outcome of an admission check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionDecision {
    /// The job may start now.
    Admit,
    /// The job must wait. Carries the human-readable reason.
    Queue(String),
}

/// FIFO admission controller. Tracks currently running demand; queued
/// jobs are considered strictly in submission order.
#[derive(Debug)]
pub struct AdmissionController {
    limits: AdmissionLimits,
    running_jobs: usize,
    running_pods: usize,
    running_cpu_millicores: u64,
    running_memory_mib: u64,
    queue: VecDeque<String>,
}

impl AdmissionController {
    pub fn new(limits: AdmissionLimits) -> Self {
        Self {
            limits,
            running_jobs: 0,
            running_pods: 0,
            running_cpu_millicores: 0,
            running_memory_mib: 0,
            queue: VecDeque::new(),
        }
    }

    /// Check a job against the budgets. Does not change state.
    pub fn check(&self, demand: JobDemand) -> AdmissionDecision {
        if demand.pods > self.limits.max_workers_per_job {
            return AdmissionDecision::Queue(format!(
                "job needs {} workers, over the per-job limit ({})",
                demand.pods, self.limits.max_workers_per_job
            ));
        }
        if self.running_jobs >= self.limits.max_concurrent_jobs {
            return AdmissionDecision::Queue(format!(
                "max concurrent jobs ({}) reached",
                self.limits.max_concurrent_jobs
            ));
        }
        if self.running_pods + demand.pods > self.limits.max_active_pods {
            return AdmissionDecision::Queue(format!(
                "max active pods ({}) would be exceeded",
                self.limits.max_active_pods
            ));
        }
        if self.running_cpu_millicores + demand.cpu_millicores
            > self.limits.max_cpu_millicores
        {
            return AdmissionDecision::Queue(format!(
                "max requested CPU ({}m) would be exceeded",
                self.limits.max_cpu_millicores
            ));
        }
        if self.running_memory_mib + demand.memory_mib > self.limits.max_memory_mib {
            return AdmissionDecision::Queue(format!(
                "max requested memory ({}Mi) would be exceeded",
                self.limits.max_memory_mib
            ));
        }
        AdmissionDecision::Admit
    }

    /// Admit a job (records its demand) or queue it. A job that exceeds
    /// a budget on its own — even with an empty cluster — is queued, not
    /// admitted; it can never run under these limits, and the reason is
    /// visible in the queue rather than failing silently.
    pub fn admit_or_queue(&mut self, job_key: String, demand: JobDemand) -> AdmissionDecision {
        match self.check(demand) {
            AdmissionDecision::Admit => {
                self.running_jobs += 1;
                self.running_pods += demand.pods;
                self.running_cpu_millicores += demand.cpu_millicores;
                self.running_memory_mib += demand.memory_mib;
                AdmissionDecision::Admit
            }
            queued @ AdmissionDecision::Queue(_) => {
                if !self.queue.contains(&job_key) {
                    self.queue.push_back(job_key);
                }
                queued
            }
        }
    }

    /// Release a finished job's demand.
    pub fn release(&mut self, demand: JobDemand) {
        self.running_jobs = self.running_jobs.saturating_sub(1);
        self.running_pods = self.running_pods.saturating_sub(demand.pods);
        self.running_cpu_millicores = self
            .running_cpu_millicores
            .saturating_sub(demand.cpu_millicores);
        self.running_memory_mib = self
            .running_memory_mib
            .saturating_sub(demand.memory_mib);
    }

    /// FIFO order: the next queued job, if any.
    pub fn next_queued(&mut self) -> Option<String> {
        self.queue.pop_front()
    }

    /// Re-queue a job at the front (it was next but still cannot run).
    pub fn requeue_front(&mut self, job_key: String) {
        self.queue.push_front(job_key);
    }

    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    pub fn running_jobs(&self) -> usize {
        self.running_jobs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demand(pods: usize, cpu: u64, mem: u64) -> JobDemand {
        JobDemand {
            pods,
            cpu_millicores: cpu,
            memory_mib: mem,
        }
    }

    fn limits() -> AdmissionLimits {
        AdmissionLimits {
            max_concurrent_jobs: 2,
            max_active_pods: 4,
            max_cpu_millicores: 1000,
            max_memory_mib: 512,
            max_workers_per_job: 16,
        }
    }

    #[test]
    fn admits_within_budgets_and_releases() {
        let mut ctl = AdmissionController::new(limits());
        assert_eq!(ctl.admit_or_queue("a".into(), demand(2, 500, 256)), AdmissionDecision::Admit);
        assert_eq!(ctl.running_jobs(), 1);
        ctl.release(demand(2, 500, 256));
        assert_eq!(ctl.running_jobs(), 0);
        assert_eq!(ctl.admit_or_queue("b".into(), demand(2, 500, 256)), AdmissionDecision::Admit);
    }

    #[test]
    fn fifo_concurrent_job_cap() {
        let mut ctl = AdmissionController::new(limits());
        assert_eq!(ctl.admit_or_queue("a".into(), demand(1, 100, 64)), AdmissionDecision::Admit);
        assert_eq!(ctl.admit_or_queue("b".into(), demand(1, 100, 64)), AdmissionDecision::Admit);
        assert!(matches!(
            ctl.admit_or_queue("c".into(), demand(1, 100, 64)),
            AdmissionDecision::Queue(_)
        ));
        assert_eq!(ctl.queued_len(), 1);
        assert_eq!(ctl.next_queued().as_deref(), Some("c"));
        // Still at the cap after release of one job, c can now run.
        ctl.release(demand(1, 100, 64));
        assert_eq!(ctl.admit_or_queue("c".into(), demand(1, 100, 64)), AdmissionDecision::Admit);
    }

    #[test]
    fn per_job_worker_cap() {
        let mut ctl = AdmissionController::new(limits());
        assert!(matches!(
            ctl.admit_or_queue("big".into(), demand(17, 100, 64)),
            AdmissionDecision::Queue(_)
        ));
        assert_eq!(ctl.running_jobs(), 0);
    }

    #[test]
    fn pod_cpu_and_memory_caps() {
        let mut ctl = AdmissionController::new(limits());
        assert!(matches!(
            ctl.admit_or_queue("a".into(), demand(5, 100, 64)),
            AdmissionDecision::Queue(_)
        ));
        assert!(matches!(
            ctl.admit_or_queue("b".into(), demand(1, 2000, 64)),
            AdmissionDecision::Queue(_)
        ));
        assert!(matches!(
            ctl.admit_or_queue("c".into(), demand(1, 100, 1024)),
            AdmissionDecision::Queue(_)
        ));
        // Queued jobs are not double-queued.
        assert_eq!(ctl.queued_len(), 3);
        assert_eq!(
            ctl.admit_or_queue("a".into(), demand(5, 100, 64)),
            AdmissionDecision::Queue("max active pods (4) would be exceeded".to_string())
        );
        assert_eq!(ctl.queued_len(), 3);
    }

    #[test]
    fn oversized_job_never_admits_but_stays_visible() {
        let mut ctl = AdmissionController::new(limits());
        // Even alone, this job exceeds the CPU budget: it queues forever
        // rather than being admitted into an impossible state.
        let d = ctl.admit_or_queue("huge".into(), demand(1, 999_999, 64));
        assert!(matches!(d, AdmissionDecision::Queue(_)));
        assert_eq!(ctl.running_jobs(), 0);
    }
}
