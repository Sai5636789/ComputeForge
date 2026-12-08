# Compute engine — C++ Monte Carlo worker

The worker is a single-purpose C++20 binary: it computes one partition of
a Monte Carlo Pi estimation and reports structured progress and results on
stdout. The Rust orchestrator creates one Kubernetes Job per partition and
parses the worker's stdout; Django persists the aggregated result. The
worker knows nothing about NATS, PostgreSQL, or Kubernetes — it reads CLI
flags, computes, and prints JSON lines.

## Layout

```text
compute-engine/
  CMakeLists.txt            # C++20, OpenMP, CTest; -march=native option
  Dockerfile                # multi-stage, libgomp1 runtime, non-root
  include/
    execution/config.hpp    # CLI parsing + validation contract
    montecarlo/rng.hpp      # splitmix64 streams (header-only)
    montecarlo/json.hpp     # minimal JSON escaping / formatting
    montecarlo/monte_carlo.hpp  # algorithm interface + record schemas
  src/
    execution/config.cpp
    montecarlo/json.cpp
    montecarlo/monte_carlo.cpp
    main.cpp                # CONFIG -> PROGRESS* -> RESULT, exit codes
  tests/
    config_tests.cpp        # parsing + validation
    monte_carlo_tests.cpp   # determinism, accuracy, progress, JSON
```

## Algorithm

Monte Carlo Pi estimation: draw uniform points in the unit square, count
the points with `x² + y² <= 1`, estimate `Pi = 4 * hits / samples`.

- **RNG:** splitmix64. Each stream is fully determined by its 64-bit
  state, so a fixed `(seed, stream index)` always reproduces the same
  sequence. Thread `i` of a task uses `stream_seed(seed, i) =
  seed + golden_ratio * (i + 1)` — streams are independent by
  construction, so threads and partitions never reuse the same points.
- **Partitioning:** the worker computes exactly the samples it is given.
  Across threads, the first `samples % threads` threads draw one extra
  sample, so thread shares sum to exactly `samples` — no sample lost or
  duplicated. Cross-partition partitioning (which task gets which samples
  and seed) is the orchestrator's job; per-partition seeds follow the
  control plane's rule `partition_seed = base_seed + partition_index`.
- **Aggregation contract:** the orchestrator sums raw hit/sample counts,
  never averages worker estimates. The RESULT record therefore carries
  `samples` and `hits`, not just the estimate.
- **Modes:** `SEQUENTIAL` (1 thread), `MULTITHREADED` (OpenMP), and
  `DISTRIBUTED` (a partition of a distributed job) all run the same code
  path; the mode is provenance carried in the RESULT record. A
  DISTRIBUTED task is just its partition — distribution lives in the
  orchestrator, not the worker.
- **Timing:** monotonic clock (`std::chrono::steady_clock`), rounded to
  whole milliseconds. Sub-millisecond tasks report 1 ms, never a
  misleading 0.

## CLI contract

```bash
compute_worker --job-id UUID --task-id UUID --samples N --seed N \
  [--partition-index N] [--threads N] [--mode SEQUENTIAL|MULTITHREADED|DISTRIBUTED]
```

Validation (all failures print `error: <reason>` to stderr and exit 2):

| Input | Rule |
| --- | --- |
| `--job-id`, `--task-id` | required, non-empty |
| `--samples` | 1 – 1,000,000,000 (matches Django `MAX_SAMPLES`) |
| `--seed` | any unsigned 64-bit integer; non-numeric and negative values rejected |
| `--partition-index` | >= 0 |
| `--threads` | 1 – 16 (matches Django `MAX_THREADS_PER_WORKER`) |
| `--mode` | SEQUENTIAL requires `--threads 1` |

Exit codes: `0` success, `2` invalid arguments, `1` any other failure.
Unknown flags are rejected. No arbitrary commands are accepted — the
binary only ever runs the Monte Carlo computation.

## Output records (stdout, newline-delimited JSON)

One `CONFIG` line first (the validated configuration), then bounded
`PROGRESS` lines, then exactly one `RESULT` line. Diagnostics go to
stderr only.

```json
{"type":"CONFIG","jobId":"…","taskId":"…","samples":1000000,"seed":42,"partitionIndex":0,"threads":1,"mode":"SEQUENTIAL"}
{"type":"PROGRESS","jobId":"…","taskId":"…","completedSamples":500000,"totalSamples":1000000}
{"type":"RESULT","jobId":"…","taskId":"…","samples":1000000,"hits":785187,"estimatedPi":3.140748,"absoluteError":0.000844653589793243,"computeDurationMs":1,"mode":"SEQUENTIAL","workerId":"htch-runtime"}
```

- **PROGRESS:** at most one report per 5% of the work (20 total) plus
  the final 100% report. Reports are monotonic and the last one is
  exactly `totalSamples`. Reports are emitted under a mutex, so lines
  never interleave; a thread holding a stale (already surpassed)
  completion count skips its report rather than going backwards — this
  matters because atomic fetch order is not lock-acquisition order
  (a real race the test suite caught: see below).
- **RESULT:** carries every field the task-result contract requires
  (`jobId`, `taskId`, `samples`, `hits`, `estimatedPi`,
  `computeDurationMs`) plus the optional `absoluteError`, `mode`, and
  `workerId` (host name — the pod name inside Kubernetes). `attempt`
  is omitted: the worker does not know its attempt number; the
  orchestrator adds it when publishing the normalized event.
- Every stdout line parses as JSON (verified by piping worker output
  through `python3 -c "json.loads"` per line).

## Build

```bash
cd compute-engine
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build -j4
ctest --test-dir build
```

### The `-march=native` finding

The hot loop is a serial splitmix64 chain, and compiler target flags
dominate its speed on this machine. Measured on this VM (AMD EPYC,
g++ 13.3, same source, 10M samples sequential):

| Build flags | 10M sequential | 50M sequential | 1B sequential |
| --- | --- | --- | --- |
| `-O3` (portable) | ~36–43 ms | ~178–184 ms | ~3545–3589 ms |
| `-O3 -march=native` | ~7 ms | ~36–37 ms | ~724–739 ms |

That is roughly **5x** from the flag alone — verified with a standalone
variant test (same RNG, plain loop vs the worker's chunked/OpenMP
structure: the structure adds <1 ms; the flag is the whole difference).

`CMakeLists.txt` therefore enables `-march=native` by default
(`COMPUTE_WORKER_NATIVE_ARCH`, disable with
`-DCOMPUTE_WORKER_NATIVE_ARCH=OFF`). This is safe for this project
because the worker image is always built on the machine that runs it
(Docker multi-stage build on the Mac targets Apple Silicon); it is NOT
suitable for a binary distributed to unknown machines. The Dockerfile
runs `ctest` during the build, so a broken worker cannot be baked into
an image.

## Kubernetes

Example Jobs (the orchestrator generates equivalent Jobs per task at
runtime; these are the reference and the manual-verification path):

- `infrastructure/kubernetes/jobs/worker-job-sequential.yaml` —
  1M samples, seed 42, partition 0, 1 thread, SEQUENTIAL.
- `infrastructure/kubernetes/jobs/worker-job-multithreaded.yaml` —
  10M samples, seed 43 (base 42 + partition 1, the control plane's
  `partition_seed` rule), partition 1, 4 threads, MULTITHREADED.

Both use `restartPolicy: Never`, `backoffLimit: 2`,
`activeDeadlineSeconds: 300`, image `computeforge/worker:latest`
(`IfNotPresent`), `runAsNonRoot`, `seccompProfile: RuntimeDefault`,
dropped capabilities, read-only root filesystem. Resource sizing rule:
**CPU limits must scale with the thread count** — 250m/1000m for 1
thread, 500m/2000m for 4 threads. A 1000m limit would throttle a
4-thread worker to one core and erase the parallel gain.

Validation here: `kubectl kustomize` renders both Jobs cleanly and a
structural check verifies apiVersion/kind, namespace, restart policy,
backoff/deadline, image, args, security contexts, and resource
requests/limits. Full `kubectl apply` validation and a live Job run
need a cluster, so they are Mac-side (no cluster in this VM).

## Tests

```bash
ctest --test-dir build   # 2/2 targets pass
```

- `config_tests` — parses a valid config; rejects missing job-id, zero
  samples, samples above the limit, threads above the limit, SEQUENTIAL
  with threads > 1, unknown mode, unknown argument.
- `monte_carlo_tests` — sequential and multithreaded determinism (same
  config reproduces the same hit count); sample preservation including
  an odd count (1,000,003) across 4 threads; statistical accuracy
  (10M samples within 0.005 of Pi, ~10 sigma; 1M within 0.01);
  DISTRIBUTED mode runs its partition and carries the mode; progress
  reporting (monotonic, ends at exactly the total, bounded, run 20
  times to shake out scheduling races); RESULT/PROGRESS JSON shapes
  match the spec examples; invalid seed/samples/threads rejected.

One real bug found by the suite: the first progress implementation
could emit a stale completion count after a newer one (fetch order is
not lock order), making the PROGRESS stream non-monotonic. The fix is
a `done > reported` watermark guard; the test now repeats the progress
scenario 20 times per run.

## Benchmarks (measured on this VM, not the Mac)

Method: `benchmarks/monte-carlo-local.sh` runs the worker binary at
1M/10M/50M samples (5 trials each) and 1B samples (3 trials), seed 42,
and appends RESULT records to
`benchmarks/monte-carlo-local-results.ndjson` (native build) and
`benchmarks/monte-carlo-portable-results.ndjson` (portable `-O3`
build). Medians below; raw records are in those files.

Native build (`-O3 -march=native`), medians:

| Samples | Sequential | 4 threads | Speedup |
| --- | --- | --- | --- |
| 1M | 1 ms | 2 ms | 0.50x |
| 10M | 7 ms | 4 ms | 1.75x |
| 50M | 37 ms | 53 ms | 0.70x |
| 1B | 739 ms | 616 ms | 1.20x |

Portable build (`-O3`), medians: 10M 43 ms seq / 9 ms 4T; 50M
184 ms / 140 ms; 1B 3589 ms / 2939 ms (1.22x at 1B).

Read these numbers with the environment in mind:

- **Sequential is stable and reproducible** (10M: 7 ms native every
  trial; 1B: 723–761 ms). The 5x native-vs-portable gap is the
  finding above, not noise.
- **Multithreaded medians are NOT reproducible on this VM.** The
  50M 4-thread trials ranged 15–75 ms across runs and the median
  flipped between 0.70x and 1.31x. This VM is a shared ~1.5-CPU cell
  (`nproc` reports 4, but the cell quota is ~1.5 CPUs), so four
  OpenMP threads contend for ~1.5 cores and the scheduler decides the
  outcome run to run. The only stable multithreaded signal is at 1B
  samples, where both builds agree on ~1.2x — just under the 1.5x
  ceiling the cell allows. On the Mac (8 performance cores) the same
  code should scale far better; the Mac measurement is the one that
  counts, and it belongs to the final benchmarking pass.
- **At 1M–50M samples the compute finishes in milliseconds**, so any
  end-to-end distributed comparison at these sizes is dominated by
  orchestration overhead (pod startup is seconds). This matches the
  earlier scratch estimate: use 1B+ samples for a meaningful
  distributed comparison, and report the small-size result honestly
  (distributed slower end-to-end) rather than hiding it.

Pi accuracy in all runs: absolute error < 0.0025 at 1M, < 0.001 at
10M, < 0.0006 at 50M, < 0.00005 at 1B — consistent with the
`1/sqrt(N)` Monte Carlo error scaling.

## Known limitations / unverified (Mac-side)

- The worker Docker image has never been built (no Docker in this VM).
  The Dockerfile is authored and runs `ctest` in its build stage, but
  the image build itself is unverified until the Mac.
- No live Kubernetes Job run: manifests are kustomize-rendered and
  structurally checked only. Pod startup, log retrieval, and
  termination need a cluster.
- Multithreaded speedups measured here are capped by this VM's
  ~1.5-CPU cell and are not representative of the Mac.
- Mandelbrot rendering is not implemented. It is a secondary workload
  (spec: only after Monte Carlo is stable) and is deferred — the
  mandatory Monte Carlo pipeline is the priority, and adding a second
  algorithm plus artifact plumbing now would dilute the verification
  of the core worker.
