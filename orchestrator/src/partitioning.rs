//! Workload partitioning: split Monte Carlo samples across workers.
//!
//! Samples are split with no loss and no duplication: the remainder goes
//! one sample each to the earliest partitions. Per-partition seeds are
//! derived deterministically from the base seed so random streams are
//! distinct across workers.

/// Split `total_samples` across `workers` partitions.
///
/// # Errors
/// Returns an error when `workers` is zero or `total_samples` is zero.
pub fn partition_samples(total_samples: u64, workers: usize) -> Result<Vec<u64>, String> {
    if workers == 0 {
        return Err("workers must be >= 1".to_string());
    }
    if total_samples == 0 {
        return Err("total_samples must be >= 1".to_string());
    }
    let base = total_samples / workers as u64;
    let remainder = (total_samples % workers as u64) as usize;
    Ok((0..workers)
        .map(|i| base + u64::from(i < remainder))
        .collect())
}

/// Deterministic, distinct seed per partition.
pub fn partition_seed(base_seed: u64, partition_index: usize) -> u64 {
    base_seed + partition_index as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_example_split() {
        assert_eq!(
            partition_samples(10_000_003, 4).unwrap(),
            vec![2_500_001, 2_500_001, 2_500_001, 2_500_000]
        );
    }

    #[test]
    fn preserves_total() {
        for (total, workers) in [(7, 4), (1, 4), (100, 1), (1_000_000, 16)] {
            let parts = partition_samples(total, workers).unwrap();
            assert_eq!(parts.len(), workers);
            assert_eq!(parts.iter().sum::<u64>(), total);
        }
    }

    #[test]
    fn rejects_invalid_inputs() {
        assert!(partition_samples(0, 4).is_err());
        assert!(partition_samples(100, 0).is_err());
    }

    #[test]
    fn seeds_are_distinct() {
        let seeds: Vec<u64> = (0..4).map(|i| partition_seed(42, i)).collect();
        assert_eq!(seeds, vec![42, 43, 44, 45]);
    }
}
