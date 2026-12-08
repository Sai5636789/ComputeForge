#!/usr/bin/env bash
# Local Monte Carlo benchmark: sequential vs 4-thread OpenMP.
#
# Runs the built worker binary at 1M / 10M / 50M samples (5 trials each)
# and 1B samples (3 trials), and appends the RESULT records as
# newline-delimited JSON to benchmarks/monte-carlo-local-results.ndjson.
# Medians are computed from that file; nothing here is a claim about the
# Mac target hardware — these are measurements on this machine only.
#
# Usage: ./benchmarks/monte-carlo-local.sh [path-to-compute_worker]
set -euo pipefail
cd "$(dirname "$0")/.."

BIN="${1:-compute-engine/build/compute_worker}"
OUT="benchmarks/monte-carlo-local-results.ndjson"
: > "$OUT"

run() {
    local samples="$1" threads="$2" mode="$3" trials="$4"
    for i in $(seq 1 "$trials"); do
        "$BIN" --job-id 11111111-1111-4111-8111-111111111111 \
            --task-id 22222222-2222-4222-8222-222222222222 \
            --samples "$samples" --seed 42 --partition-index 0 \
            --threads "$threads" --mode "$mode" 2>/dev/null \
            | grep '"type":"RESULT"' >> "$OUT"
    done
}

for s in 1000000 10000000 50000000; do
    run "$s" 1 SEQUENTIAL 5
    run "$s" 4 MULTITHREADED 5
done
run 1000000000 1 SEQUENTIAL 3
run 1000000000 4 MULTITHREADED 3

echo "wrote $OUT ($(wc -l < "$OUT") RESULT records)"
