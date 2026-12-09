//! Result aggregation for Monte Carlo jobs.
//!
//! Aggregation sums raw hit and sample counts — worker estimates are
//! never averaged. A task contributes exactly once: the first valid
//! RESULT for a logical task is accepted, later duplicates (retried
//! attempts, replayed log lines) are ignored and counted. Aggregation
//! succeeds only when every required task has an accepted result and
//! the summed samples equal the requested total.

use std::collections::HashMap;
use uuid::Uuid;

use crate::contracts::{JobTaskSpec, WorkerResult, REFERENCE_PI};

/// The final aggregated result of one job.
#[derive(Debug, Clone, PartialEq)]
pub struct AggregatedResult {
    pub total_samples: u64,
    pub total_hits: u64,
    pub estimated_pi: f64,
    pub absolute_error: f64,
    pub workers: usize,
    pub threads_per_worker: u32,
    pub compute_duration_ms: u64,
    pub end_to_end_duration_ms: u64,
    pub failure_count: u32,
    pub retry_count: u32,
    /// Per-task results, in partition order.
    pub task_results: Vec<TaskAggregate>,
}

/// One accepted task contribution.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskAggregate {
    pub task_id: Uuid,
    pub partition_index: usize,
    pub samples: u64,
    pub hits: u64,
    pub estimated_pi: f64,
    pub compute_duration_ms: u64,
    pub attempt: u32,
}

/// Accumulates accepted task results for one job.
#[derive(Debug, Default)]
pub struct Aggregator {
    expected_total_samples: u64,
    tasks: HashMap<Uuid, TaskAggregate>,
    duplicate_results_ignored: u32,
}

impl Aggregator {
    pub fn new(expected_total_samples: u64) -> Self {
        Self {
            expected_total_samples,
            tasks: HashMap::new(),
            duplicate_results_ignored: 0,
        }
    }

    /// Accept a validated RESULT for a task. The first valid result wins;
    /// any later result for the same task is a duplicate and is ignored.
    /// Returns `true` when the result was accepted.
    pub fn accept(&mut self, task: &JobTaskSpec, result: &WorkerResult, attempt: u32) -> bool {
        if self.tasks.contains_key(&task.task_id) {
            self.duplicate_results_ignored += 1;
            return false;
        }
        self.tasks.insert(
            task.task_id,
            TaskAggregate {
                task_id: task.task_id,
                partition_index: task.partition_index,
                samples: result.samples,
                hits: result.hits,
                estimated_pi: result.estimated_pi,
                compute_duration_ms: result.compute_duration_ms,
                attempt,
            },
        );
        true
    }

    pub fn duplicates_ignored(&self) -> u32 {
        self.duplicate_results_ignored
    }

    /// True when every required task has an accepted result.
    pub fn is_complete(&self, required: usize) -> bool {
        self.tasks.len() == required
    }

    /// Aggregate. Fails when not every task is present or the summed
    /// samples do not equal the requested total — a mismatch means a
    /// sample was lost or double-counted, and the result must not ship.
    #[allow(clippy::too_many_arguments)]
    pub fn aggregate(
        &self,
        required_tasks: &[JobTaskSpec],
        threads_per_worker: u32,
        end_to_end_duration_ms: u64,
        failure_count: u32,
        retry_count: u32,
    ) -> Result<AggregatedResult, String> {
        if !self.is_complete(required_tasks.len()) {
            return Err(format!(
                "cannot aggregate: {}/{} tasks have results",
                self.tasks.len(),
                required_tasks.len()
            ));
        }
        let total_samples: u64 = self.tasks.values().map(|t| t.samples).sum();
        if total_samples != self.expected_total_samples {
            return Err(format!(
                "sample total mismatch: aggregated {total_samples}, expected {}",
                self.expected_total_samples
            ));
        }
        let total_hits: u64 = self.tasks.values().map(|t| t.hits).sum();
        let estimated_pi = if total_samples == 0 {
            0.0
        } else {
            4.0 * total_hits as f64 / total_samples as f64
        };
        let mut task_results: Vec<TaskAggregate> = self.tasks.values().cloned().collect();
        task_results.sort_by_key(|t| t.partition_index);
        Ok(AggregatedResult {
            total_samples,
            total_hits,
            estimated_pi,
            absolute_error: (estimated_pi - REFERENCE_PI).abs(),
            workers: required_tasks.len(),
            threads_per_worker,
            compute_duration_ms: task_results.iter().map(|t| t.compute_duration_ms).sum(),
            end_to_end_duration_ms,
            failure_count,
            retry_count,
            task_results,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::WorkerResult;

    fn task(id: &str, index: usize, samples: u64, seed: u64) -> JobTaskSpec {
        JobTaskSpec {
            task_id: Uuid::parse_str(id).unwrap(),
            partition_index: index,
            samples,
            seed,
        }
    }

    fn result(job: &str, task_id: &str, samples: u64, hits: u64) -> WorkerResult {
        WorkerResult {
            job_id: Uuid::parse_str(job).unwrap(),
            task_id: Uuid::parse_str(task_id).unwrap(),
            samples,
            hits,
            estimated_pi: 4.0 * hits as f64 / samples as f64,
            absolute_error: 0.0,
            compute_duration_ms: 10,
            mode: "DISTRIBUTED".to_string(),
            worker_id: "w".to_string(),
        }
    }

    const JOB: &str = "99999999-9999-4999-8999-999999999999";

    #[test]
    fn sums_counts_never_averages_estimates() {
        // Unequal partitions: averaging the two estimates (3.0 and 4.0)
        // would give 3.5, but the correct aggregate is the raw-count sum.
        let tasks = vec![
            task("11111111-1111-4111-8111-111111111111", 0, 100, 42),
            task("22222222-2222-4222-8222-222222222222", 1, 300, 43),
        ];
        let mut agg = Aggregator::new(400);
        // Task 0: 75/100 inside -> pi 3.0. Task 1: 300/300 inside -> pi 4.0.
        let r0 = WorkerResult {
            estimated_pi: 3.0,
            ..result(JOB, "11111111-1111-4111-8111-111111111111", 100, 75)
        };
        let r1 = WorkerResult {
            estimated_pi: 4.0,
            ..result(JOB, "22222222-2222-4222-8222-222222222222", 300, 300)
        };
        assert!(agg.accept(&tasks[0], &r0, 1));
        assert!(agg.accept(&tasks[1], &r1, 1));
        let out = agg.aggregate(&tasks, 2, 50, 0, 0).unwrap();
        assert_eq!(out.total_samples, 400);
        assert_eq!(out.total_hits, 375);
        assert_eq!(out.estimated_pi, 4.0 * 375.0 / 400.0); // 3.75, not 3.5
        assert_ne!(out.estimated_pi, 3.5);
    }

    #[test]
    fn duplicate_results_ignored_and_not_double_counted() {
        let tasks = vec![task("11111111-1111-4111-8111-111111111111", 0, 100, 42)];
        let mut agg = Aggregator::new(100);
        let r = result(JOB, "11111111-1111-4111-8111-111111111111", 100, 78);
        assert!(agg.accept(&tasks[0], &r, 1));
        // A retried attempt delivers a second RESULT for the same task.
        let r2 = WorkerResult {
            compute_duration_ms: 20,
            ..r.clone()
        };
        assert!(!agg.accept(&tasks[0], &r2, 2));
        assert_eq!(agg.duplicates_ignored(), 1);
        let out = agg.aggregate(&tasks, 2, 50, 0, 1).unwrap();
        assert_eq!(out.total_samples, 100);
        assert_eq!(out.total_hits, 78);
        assert_eq!(out.compute_duration_ms, 10); // first result's duration, not 30
    }

    #[test]
    fn incomplete_or_mismatched_totals_refuse_to_aggregate() {
        let tasks = vec![
            task("11111111-1111-4111-8111-111111111111", 0, 100, 42),
            task("22222222-2222-4222-8222-222222222222", 1, 300, 43),
        ];
        let mut agg = Aggregator::new(400);
        let r = result(JOB, "11111111-1111-4111-8111-111111111111", 100, 78);
        agg.accept(&tasks[0], &r, 1);
        assert!(agg.aggregate(&tasks, 2, 50, 0, 0).is_err());

        // A result with the wrong sample count can never make the total
        // match, so aggregation refuses even when all tasks report.
        let mut agg = Aggregator::new(400);
        agg.accept(&tasks[0], &r, 1);
        let wrong = result(JOB, "22222222-2222-4222-8222-222222222222", 299, 200);
        agg.accept(&tasks[1], &wrong, 1);
        assert!(agg.aggregate(&tasks, 2, 50, 0, 0).is_err());
    }
}
