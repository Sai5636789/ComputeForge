// Monte Carlo Pi estimation — algorithm interface.
//
// One function covers sequential, multithreaded, and distributed execution:
// a task always computes its own partition of samples with its own seed.
// The orchestrator (not the worker) decides how partitions map to
// Kubernetes Jobs; DISTRIBUTED mode therefore runs exactly like
// MULTITHREADED here, with the mode carried in the result for provenance.
//
// Random streams are independent per thread (splitmix64, seeded from the
// task seed plus the thread index), hits are combined with an integer
// OpenMP reduction, and progress is reported through a callback at bounded
// intervals. The same configuration always produces the same hit count.

#pragma once

#include <cstdint>
#include <functional>
#include <string>

#include "execution/config.hpp"

namespace computeforge {

// Reference value of Pi used for the absolute-error calculation.
inline constexpr double kReferencePi = 3.14159265358979323846;

// Outcome of one Monte Carlo task execution.
struct MonteCarloResult {
    std::uint64_t samples = 0;        // samples actually drawn (== requested)
    std::uint64_t hits = 0;           // points inside the unit circle
    double estimated_pi = 0.0;        // 4 * hits / samples
    double absolute_error = 0.0;      // |estimated_pi - kReferencePi|
    std::uint64_t compute_duration_ms = 0;  // monotonic-clock wall time
    std::string worker_id;            // host name (pod name in Kubernetes)
    std::string mode;                 // SEQUENTIAL | MULTITHREADED | DISTRIBUTED
};

// Called with (completed_samples, total_samples) at bounded intervals.
// Invocations are monotonic, end at exactly total_samples, and number at
// most ~21 for any job size.
using ProgressCallback = std::function<void(std::uint64_t, std::uint64_t)>;

// Run the Monte Carlo estimation for the given validated config.
// The result's samples field always equals config.samples.
MonteCarloResult run_monte_carlo(const WorkerConfig& config, ProgressCallback progress);

// Serialize a result as one JSON object line matching
// shared-contracts/results/task-result.schema.json (plus "type":"RESULT").
std::string result_to_json(const WorkerConfig& config, const MonteCarloResult& result);

// Serialize a progress record as one JSON object line.
std::string progress_to_json(const WorkerConfig& config, std::uint64_t completed,
                             std::uint64_t total);

}  // namespace computeforge
