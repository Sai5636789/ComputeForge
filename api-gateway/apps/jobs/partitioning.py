"""Deterministic workload partitioning.

Samples are split across workers with no loss and no duplication: the
remainder goes one sample each to the earliest partitions, matching the
spec example (10,000,003 samples / 4 workers ->
2,500,001, 2,500,001, 2,500,001, 2,500,000).
Per-partition seeds are derived deterministically from the base seed so
random streams are distinct across workers.
"""


def partition_samples(total_samples, workers):
    """Return a list of per-worker sample counts summing to total_samples."""
    if workers < 1:
        raise ValueError("workers must be >= 1")
    if total_samples < 1:
        raise ValueError("total_samples must be >= 1")
    base, remainder = divmod(total_samples, workers)
    return [base + (1 if i < remainder else 0) for i in range(workers)]


def partition_seed(base_seed, partition_index):
    """Deterministic, distinct seed per partition."""
    return base_seed + partition_index
