# Benchmarking — Monte Carlo Pi estimation

Measured performance for the ComputeForge C++ Monte Carlo worker:
sequential vs OpenMP multithreaded execution on local hardware, plus the
status of the distributed (Kubernetes) leg. Every number below is a real
measurement from the runs recorded in
`benchmarks/monte-carlo-local-results.ndjson`, or is explicitly labelled
as an **estimate** or **UNVERIFIED**. Nothing here is a claim about the
Mac target hardware.

## Method

### Harness

- `scripts/benchmark.sh` — entry point. Builds the worker if needed,
  runs `benchmarks/monte-carlo-local.sh`, then prints a median table
  with speedups from the raw records.
- `benchmarks/monte-carlo-local.sh` — runs the worker binary at 1M /
  10M / 50M samples (5 trials each) and 1B samples (3 trials), seed 42,
  and appends the worker's `RESULT` JSON records to
  `benchmarks/monte-carlo-local-results.ndjson`.
- The results file currently holds **36 RESULT records** (5 trials x 2
  modes x 3 sizes = 30, plus 3 trials x 2 modes at 1B = 6).
- **Identical sample counts across modes:** sequential and
  multithreaded runs use the same total samples and the same seed, so
  the comparison is compute time for the same work, not different work.
- **Repeated trials, median reporting:** medians are computed from the
  recorded trials. Medians are used instead of means because the
  multithreaded trials on this machine have large outliers (see noise
  ranges below); a mean would be dominated by a single slow trial.
- **Speedup** is defined as `baseline execution time / compared
  execution time`, with sequential as the baseline. Parallel
  efficiency is only reported where the effective processing-resource
  comparison is meaningful (see "Interpretation").

### What is timed

The worker's `computeDurationMs` is the monotonic-clock duration of
the computation itself (splitmix64 sampling loop), rounded to whole
milliseconds, with a 1 ms floor for completed tasks. It does **not**
include process startup, CLI parsing, or output formatting — those are
sub-millisecond here and are not the quantity under test. Orchestration
overhead (pod startup, NATS, aggregation) is a separate quantity and is
discussed under "Distributed leg" below; local process time and
Kubernetes end-to-end time are never compared as if they were the same
thing.

### Estimate anchor (NOT measured results)

An earlier scratch estimate is recorded in
`~/workspace/goals/computeforge-in-5-days/docs/BENCHMARK_ESTIMATE.md`.
It is an **estimate, not a measured ComputeForge result**: it used a
standalone scratch program (not the worker binary) and estimated the
distributed leg from reasoning about pod startup (~1–3 s) rather than
from any cluster run. Its headline expectations — sequential ~8 ms at
10M samples, multithreaded ~1.5x, and end-to-end distributed being far
slower than local compute at these sizes because orchestration
dominates — are consistent with the measurements below, but the
estimate's numbers must not be quoted as ComputeForge measurements.
The measured numbers in this document supersede it.

## Hardware and compiler settings

All measurements in this document were taken on **this VM**, not the
Mac target:

| Item | Value |
| --- | --- |
| Machine | Linux x86_64, Ubuntu 24.04.5 LTS |
| CPU | 4 vCPUs visible (`nproc` reports 4), but a **shared ~1.5-CPU cell** — the effective quota is ~1.5 cores, so 4 OpenMP threads contend for ~1.5 cores |
| RAM | 8 GB (tight; `MemAvailable` was ~320 MB at one point during the build) |
| Compiler | g++ 13.3.0 |
| Language / standard | C++20 |
| Optimization | `-O3` with `-march=native` (default via `COMPUTE_WORKER_NATIVE_ARCH=ON` in `compute-engine/CMakeLists.txt`) |
| OpenMP | via `OpenMP::OpenMP_CXX`; 4 threads for the multithreaded runs |
| RNG | splitmix64, independent per-thread streams (`seed + golden_ratio * (i+1)`) |
| Worker binary | `compute-engine/build/compute_worker` (native build) |

The `-march=native` flag matters enormously on this machine: the hot
loop is a serial splitmix64 chain, and the same source compiled portable
(`-O3` only) is roughly **5x slower** (10M samples sequential ~36 ms
portable vs ~7 ms native; 1B sequential ~3589 ms portable vs ~739 ms
native). That gap is a compiler-target effect, not noise, and it is
verified with a standalone variant test (see `docs/compute-engine.md`).
The portable-build records live in
`benchmarks/monte-carlo-portable-results.ndjson` for reference; the
tables below are the native build only.

**Mac re-measurement is required.** The Mac target is Apple Silicon
with 8 performance cores and a different compiler target; the numbers
here describe this VM's shared cell, not the Mac. In particular,
multithreaded speedups measured here are capped by the ~1.5-CPU quota
and are not representative of the Mac.

## Measured results — sequential vs 4-thread OpenMP

Medians from the repeated trials in
`benchmarks/monte-carlo-local-results.ndjson`. Speedup =
sequential median / multithreaded median.

| Samples | Sequential (median) | 4-thread (median) | Speedup | 4-thread trial range |
| --- | --- | --- | --- | --- |
| 1,000,000 | 1.0 ms | 7.0 ms | 0.14x | 3–29 ms |
| 10,000,000 | 8.0 ms | 7.0 ms | 1.14x | 3–26 ms |
| 50,000,000 | 37.0 ms | 16.0 ms | 2.31x | 10–70 ms |
| 1,000,000,000 | 785 ms | 608 ms | 1.29x | 591–704 ms |

Raw trial values (ms), for auditability:

| Samples | Sequential trials | 4-thread trials |
| --- | --- | --- |
| 1M | 1, 1, 1, 1, 1 | 3, 7, 7, 8, 29 |
| 10M | 7, 7, 8, 8, 8 | 3, 7, 7, 10, 26 |
| 50M | 37, 37, 37, 38, 69 | 10, 11, 16, 27, 70 |
| 1B | 732, 785, 785 | 591, 608, 704 |

### Earlier single-run anchor (superseded by the medians above)

An earlier single-run pass recorded 1B samples at sequential 739 ms /
4-thread 616 ms = **1.20x**. That was one run, not a median, and it is
kept here only as the earlier anchor; the median table above (785 ms /
608 ms = 1.29x) is the current result. The two agree within trial noise.

### Numerical error

Pi error shrinks with sample count, consistent with the `1/sqrt(N)`
Monte Carlo error scaling:

| Samples | Absolute error in estimated Pi |
| --- | --- |
| 1M | 0.0025 |
| 1B | 0.000014 |

Across all recorded runs: absolute error < 0.0025 at 1M, < 0.001 at
10M, < 0.0006 at 50M, < 0.00005 at 1B. (The 1B figure above is the
best recorded run; the worst 1B run in the file is 0.000046, still
within the < 0.00005 bound.) Every run's estimate is statistically
consistent with Pi; no run produced a wrong answer.

## Interpretation

- **Sequential execution is stable and reproducible.** 1M sequential
  is 1 ms on every trial; 10M is 7–8 ms; 50M is 37–38 ms (one 69 ms
  outlier); 1B is 732–785 ms. Sequential timings can be trusted as
  measurements of the code on this machine.
- **Multithreaded execution is noisy on this shared cell.** The
  4-thread trials swing widely run to run (1M: 3–29 ms; 50M: 10–70 ms;
  1B: 591–704 ms). Four OpenMP threads contend for ~1.5 cores, so the
  scheduler decides the outcome each run. Multithreaded medians here
  are **not reproducible** — re-running the harness can move a median
  (the 50M 4-thread median flipped between 0.70x and 1.31x speedup
  across earlier passes). Treat the multithreaded column as an
  indication of the range, not a precise measurement.
- **1M samples is too small to benefit from threads.** At 1M the
  compute is ~1 ms sequential; thread startup and OpenMP overhead
  dominate, and 4 threads are 7x slower (0.14x). This is expected, not
  a defect: parallelising a 1 ms job cannot win.
- **At 1B samples there is a modest, real gain: 1.29x.** Both the
  native and portable builds agree on ~1.2x at 1B, and it sits just
  under the 1.5x ceiling the shared cell's CPU quota allows — which is
  exactly what the hardware predicts. The 2.31x median at 50M is
  **not** a trustworthy speedup: it comes from a noisy 16 ms median
  against a 10–70 ms spread, and it exceeds the cell's ~1.5x CPU
  ceiling, so it is almost certainly a scheduling artifact of the
  shared cell rather than real parallel efficiency. Do not quote 2.31x
  as the parallel speedup; the honest headline is **~1.2–1.3x at 1B,
  capped by the ~1.5-CPU quota**.
- **Parallel efficiency is not reported as a headline number**, because
  the effective processing resource here is a shared ~1.5-CPU quota,
  not 4 dedicated cores — the "4 threads" denominator would be
  misleading. On the Mac (8 performance cores) the same code should
  scale far better, and efficiency becomes meaningful there.
- **At 1M–50M samples the compute finishes in milliseconds**, so any
  end-to-end distributed comparison at these sizes is dominated by
  orchestration overhead (pod startup is seconds). The spec
  anticipates this. The 1B size was added precisely so the comparison
  is meaningful: at 1B the compute is ~0.6–0.8 s, the same order of
  magnitude as orchestration, instead of three orders smaller.

## Distributed leg — UNVERIFIED / Mac-side

The distributed leg (Strategy C: multiple Kubernetes workers with
bounded thread counts) **was not run**. There is no Kubernetes cluster
in this VM — Docker cannot run here (`setns: operation not permitted`),
so k3d/kind cannot create a cluster, the C++ worker image has never
been built, and no Kubernetes Job has ever been created by the
orchestrator. No distributed numbers exist, and none are presented
here.

**Honest expectation (from the estimate anchor, NOT measured):** for
the 10M-sample job the compute per pod is ~2 ms — the same order as
one thread's share — while end-to-end distributed execution is
dominated by orchestration: pod scheduling + container start on a
single-node cluster is ~1–3 s with the image cached (10 s+ on first
pull), plus NATS + aggregation ~0.1 s. So a 10M-sample job would be
~1–3 s end-to-end distributed vs ~8 ms sequential — an end-to-end
speedup of ~0.01x (much slower). For 50M: ~0.01–0.04x. The distributed
win only appears at much larger workloads (e.g. 1B+ samples, where
compute is seconds) or heavier per-sample work. This expectation must
be replaced by measurement on the Mac; it is recorded here so the
Mac run has something to test against, not as a result.

### What to measure on the Mac

Run the distributed leg on the Mac cluster and record, per workload
size (1M / 10M / 50M / 1B) and worker count (1 / 2 / 4):

- **End-to-end duration** — from job submission (API) to the final
  `JOB_COMPLETED` event / persisted result. This is the user-visible
  number.
- **Pod startup overhead** — time from Kubernetes Job creation to the
  first worker PROGRESS line (scheduling + image pull + container
  start). Expect ~1–3 s cached, 10 s+ on first pull; record both.
- **Compute duration per worker** — the worker's own
  `computeDurationMs` from its RESULT record, so compute can be
  separated from orchestration.
- **Aggregation overhead** — time from the last task RESULT to the
  published `JOB_COMPLETED` (Rust aggregation + Django persistence).
- **Throughput** — total samples / end-to-end duration, and total
  samples / summed compute duration, reported separately so the two
  are never confused.
- **Numerical error and sample accounting** — estimated Pi vs
  reference, and confirmation that summed task samples equal the
  requested total (no loss, no duplication).
- **Failure count** — any pod failures / retries during the run.
- **Speedup and efficiency** — end-to-end speedup vs sequential, and
  compute-only speedup vs sequential, reported as two separate numbers
  with the distinction stated. Parallel efficiency only where the
  effective processing-resource comparison is meaningful (on a
  single-node Mac, worker count vs available performance cores).

If distributed execution is slower end-to-end on the single-node Mac,
report that result and explain startup overhead, CPU contention,
virtualization, and messaging costs — do not hide it.

## Research question and honest answer

**Research question:** "How do workload partitioning, parallel
execution, and Kubernetes orchestration overhead affect computational
performance and reliability in resource-constrained environments?"

**What the measurements support:**

- Workload partitioning is exact and lossless at the control-plane
  level: Django and the Rust orchestrator agree on the partition rule
  (remainder to earliest partitions, per-partition seeds =
  base + index), verified by unit tests and by live API runs (a
  1,000,003-sample job splits 250001/250001/250001/250000). No samples
  are lost or duplicated by partitioning.
- Parallel execution on this VM gives a modest ~1.2–1.3x at 1B
  samples, capped by the shared ~1.5-CPU quota, and loses at small
  sizes (0.14x at 1M) where thread overhead dominates. The code is
  correct; the hardware is the limit.
- Kubernetes orchestration overhead **dominates** end-to-end time at
  the spec's 1M–50M sizes (seconds of pod startup vs milliseconds of
  compute) — but this is an expectation from the estimate anchor, not
  a measurement, because no cluster run exists yet.
- Reliability behaviour that *was* verified live (no cluster): the
  orchestrator fails a job fast and honestly with
  `kubernetes_unavailable` when there is no cluster; duplicate
  `JOB_SUBMITTED` delivery does not duplicate work (Django events
  unchanged 4 → 4); cancellation is honoured across an orchestrator
  restart; telemetry recovers from Django's authoritative records
  after a restart. See `tests/e2e/README.md` for the failure matrix.

**What the measurements do NOT support:**

- A single-node Kubernetes experiment demonstrates **containerized
  parallel execution, NOT verified multi-machine scalability**. No
  multi-machine claim can be made from single-node tests, and none is
  made here.
- **No exactly-once claim.** The system is designed for at-least-once
  delivery with idempotent handling (durable consumers, `ProcessedEvent`
  dedup, first-valid-RESULT-wins aggregation); exactly-once distributed
  execution is explicitly not claimed.
- No distributed speedup, efficiency, or orchestration-overhead number
  is verified. Those await the Mac cluster run.

## Limitations

- All numbers are from one shared, resource-constrained VM cell, not
  the Apple Silicon Mac target. Multithreaded medians are noisy and
  not reproducible here; the Mac re-measurement is the one that
  counts.
- The worker was benchmarked as a local process, not as a container
  in Kubernetes. Container overhead (image pull, cgroup limits,
  non-root user) is not included in any number above.
- Only the Monte Carlo workload is benchmarked. Mandelbrot is not
  implemented (secondary workload, deferred).
- Only 4 threads were tested for the multithreaded leg (the spec's
  "1, 2, 4 workers" distributed matrix needs a cluster). Thread
  counts 2 and 8 were not measured locally.
- The 1B runs are only 3 trials per mode; the median is therefore
  coarse. The 50M sequential run has one 69 ms outlier against 37–38
  ms siblings — included in the raw table, not hidden.
- The `-march=native` default means the benchmarked binary is tuned
  to the build machine. A binary built on one machine and run on
  another would not reproduce these numbers; the Docker multi-stage
  build always builds on the machine that runs it, which is why this
  is safe for this project and not in general.

## How to re-run

Local (no cluster needed — sequential vs OpenMP only):

```bash
./scripts/benchmark.sh
# or, explicitly:
./benchmarks/monte-carlo-local.sh compute-engine/build/compute_worker
python3 - <<'EOF'
import json, statistics
from collections import defaultdict
rows = defaultdict(list)
for line in open("benchmarks/monte-carlo-local-results.ndjson"):
    r = json.loads(line)
    rows[(r["samples"], r["mode"])].append(r["computeDurationMs"])
for k in sorted(rows):
    print(k, sorted(rows[k]), "median", statistics.median(rows[k]))
EOF
```

Notes:

- `benchmarks/monte-carlo-local.sh` **truncates and rewrites**
  `benchmarks/monte-carlo-local-results.ndjson` on each run. Copy the
  file aside first if the current 36 records need preserving.
- The script defaults to `compute-engine/build/compute_worker`; pass
  a different binary path as the first argument to benchmark another
  build (e.g. a portable `-DCOMPUTE_WORKER_NATIVE_ARCH=OFF` build).
- Re-running on different hardware produces different numbers — that
  is expected. Record the hardware, compiler, flags, and trial counts
  alongside any new table, exactly as this document does.
- The distributed leg cannot be re-run here. On the Mac, with a live
  cluster: submit DISTRIBUTED jobs via the API at each size/worker
  count, read end-to-end duration from the job's timestamps, compute
  duration from the workers' RESULT records, and startup/aggregation
  overhead from the event timeline — then append a measured
  distributed table to this document and mark this section verified.
