#!/usr/bin/env bash
# Reproducible local benchmark: sequential vs OpenMP Monte Carlo.
#
# Runs benchmarks/monte-carlo-local.sh (5 trials at 1M/10M/50M samples,
# 3 trials at 1B, sequential + 4-thread) and prints a median table with
# speedups. Numbers are measurements on THIS machine only — this VM is
# a shared ~1.5-CPU cell, so multithreaded medians are noisy and the
# Mac re-measurement is the one that counts. The distributed leg needs
# a live cluster and is NOT run here; see docs/benchmarking.md for the
# honest expectation (orchestration overhead dominates at these sizes).
#
# Usage: ./scripts/benchmark.sh [path-to-compute_worker]
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

BIN="${1:-compute-engine/build/compute_worker}"
if [ ! -x "${BIN}" ]; then
  echo "Building the worker first..."
  cmake -S compute-engine -B compute-engine/build >/dev/null
  cmake --build compute-engine/build >/dev/null
fi

./benchmarks/monte-carlo-local.sh "${BIN}"

python3 - "$@" <<'EOF'
import json, statistics, sys
from collections import defaultdict

rows = defaultdict(list)
with open("benchmarks/monte-carlo-local-results.ndjson") as f:
    for line in f:
        r = json.loads(line)
        rows[(r["samples"], r["mode"])].append(r["computeDurationMs"])

print(f"{'samples':>12} {'mode':>14} {'trials':>6} {'median ms':>10} {'speedup':>8} {'pi err':>10}")
for samples in (1_000_000, 10_000_000, 50_000_000, 1_000_000_000):
    seq = rows.get((samples, "SEQUENTIAL"), [])
    par = rows.get((samples, "MULTITHREADED"), [])
    if not seq:
        continue
    med_seq = statistics.median(seq)
    med_par = statistics.median(par) if par else None
    speed = f"{med_seq / med_par:.2f}x" if med_par else "-"
    print(f"{samples:>12,} {'SEQUENTIAL':>14} {len(seq):>6} {med_seq:>10.1f} {'-':>8} {'':>10}")
    if par:
        print(f"{samples:>12,} {'MULTITHREADED':>14} {len(par):>6} {med_par:>10.1f} {speed:>8} {'':>10}")
print("\nRaw RESULT records: benchmarks/monte-carlo-local-results.ndjson")
print("Distributed (Kubernetes) leg: NOT run here — no cluster in this VM.")
EOF
