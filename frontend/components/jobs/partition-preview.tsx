/**
 * Exact task partition preview — the same remainder-to-earliest rule the
 * Django backend applies (jobs.partitioning.partition_samples), rendered
 * live as the user edits the submission form.
 */
export interface Partition {
  index: number;
  samples: number;
  seed: number;
}

export function partitionSamples(total: number, workers: number, baseSeed: number): Partition[] {
  const base = Math.floor(total / workers);
  const remainder = total % workers;
  return Array.from({ length: workers }, (_, i) => ({
    index: i,
    samples: base + (i < remainder ? 1 : 0),
    seed: baseSeed + i,
  }));
}

export default function PartitionPreview({
  samples,
  workers,
  seed,
  mode,
}: {
  samples: number;
  workers: number;
  seed: number;
  mode: string;
}) {
  if (!Number.isFinite(samples) || samples <= 0 || !Number.isFinite(workers) || workers < 1) {
    return (
      <p className="text-[13px] text-cf-text-muted">
        Enter a valid sample count and worker count to see the exact task partition.
      </p>
    );
  }
  const partitions = partitionSamples(samples, workers, seed);
  return (
    <div>
      <div className="mb-3 flex items-baseline justify-between">
        <span className="text-[13px] font-medium text-cf-text">
          {workers} {workers === 1 ? "task" : "tasks"} &middot; {mode}
        </span>
        <span className="tnum font-mono text-xs text-cf-text-muted">
          {samples.toLocaleString()} total samples
        </span>
      </div>
      <div className="space-y-1.5">
        {partitions.map((p) => (
          <div
            key={p.index}
            className="flex items-center justify-between rounded-md border border-cf-border bg-cf-surface px-3 py-2 text-[13px]"
          >
            <span className="font-mono text-xs text-cf-text-muted">
              task-{p.index}
            </span>
            <span className="tnum font-mono text-cf-text-secondary">
              {p.samples.toLocaleString()} samples
            </span>
            <span className="font-mono text-xs text-cf-text-faint">seed {p.seed}</span>
          </div>
        ))}
      </div>
      <p className="mt-3 text-xs leading-relaxed text-cf-text-muted">
        The remainder is distributed one sample at a time to the earliest
        partitions, so the split is deterministic and reproducible from the seed.
      </p>
    </div>
  );
}
