// Tests for the Monte Carlo Pi estimator: determinism, sample
// preservation, statistical accuracy, progress reporting, result
// serialization, and invalid input handling.
//
// Tolerances are statistical, not exact: independent random streams are
// not expected to produce identical estimates, so accuracy checks use
// bounds many standard deviations wide (sigma of the Pi estimate at
// 10M samples is ~0.0005; the 10M tolerance below is 10x that).

#include <cmath>
#include <cstdint>
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>

#include "execution/config.hpp"
#include "montecarlo/monte_carlo.hpp"

namespace {

constexpr double kPi = 3.14159265358979323846;

int failures = 0;

void check(bool condition, const std::string& name) {
    if (!condition) {
        std::cerr << "FAIL: " << name << '\n';
        ++failures;
    }
}

computeforge::WorkerConfig config(std::uint64_t samples, std::uint64_t seed, int threads,
                                  const std::string& mode) {
    computeforge::WorkerConfig c;
    c.job_id = "job-test";
    c.task_id = "task-test";
    c.samples = samples;
    c.seed = seed;
    c.partition_index = 0;
    c.threads = threads;
    c.mode = mode;
    return c;
}

computeforge::WorkerConfig parse(std::vector<std::string> args) {
    std::vector<char*> argv;
    argv.push_back(const_cast<char*>("compute_worker"));
    for (auto& arg : args) {
        argv.push_back(const_cast<char*>(arg.data()));
    }
    return computeforge::parse_args(static_cast<int>(argv.size()), argv.data());
}

template <typename F>
bool throws_invalid_argument(F&& f) {
    try {
        f();
    } catch (const std::invalid_argument&) {
        return true;
    }
    return false;
}

}  // namespace

int main() {
    using namespace computeforge;

    // Determinism: the same fixed configuration reproduces the same result.
    auto seq_a = run_monte_carlo(config(1'000'000, 42, 1, "SEQUENTIAL"), nullptr);
    auto seq_b = run_monte_carlo(config(1'000'000, 42, 1, "SEQUENTIAL"), nullptr);
    check(seq_a.hits == seq_b.hits, "sequential run is deterministic");
    check(seq_a.estimated_pi == seq_b.estimated_pi, "sequential pi is deterministic");

    auto par_a = run_monte_carlo(config(1'000'000, 42, 4, "MULTITHREADED"), nullptr);
    auto par_b = run_monte_carlo(config(1'000'000, 42, 4, "MULTITHREADED"), nullptr);
    check(par_a.hits == par_b.hits, "multithreaded run is deterministic");

    // Different thread counts use different streams, so estimates differ in
    // general — but both must stay accurate.
    check(std::fabs(seq_a.estimated_pi - kPi) < 0.01, "sequential 1M accuracy");
    check(std::fabs(par_a.estimated_pi - kPi) < 0.01, "multithreaded 1M accuracy");

    // Sample preservation, including an odd count split across 4 threads.
    auto odd = run_monte_carlo(config(1'000'003, 7, 4, "MULTITHREADED"), nullptr);
    check(odd.samples == 1'000'003, "odd sample count preserved across 4 threads");
    check(odd.hits > 0 && odd.hits < odd.samples, "hits within (0, samples)");

    // Tighter accuracy at 10M samples (tolerance is ~10 sigma).
    auto big = run_monte_carlo(config(10'000'000, 42, 1, "SEQUENTIAL"), nullptr);
    check(std::fabs(big.estimated_pi - kPi) < 0.005, "sequential 10M accuracy");
    check(big.absolute_error == std::fabs(big.estimated_pi - kPi),
          "absolute error matches estimate");
    check(big.compute_duration_ms >= 0, "duration is non-negative");
    check(!big.worker_id.empty(), "worker id is populated");
    check(big.mode == "SEQUENTIAL", "result carries the execution mode");

    // DISTRIBUTED mode runs its partition like MULTITHREADED; the mode is
    // provenance, not a different code path.
    auto dist = run_monte_carlo(config(1'000'000, 43, 2, "DISTRIBUTED"), nullptr);
    check(dist.mode == "DISTRIBUTED", "distributed result carries DISTRIBUTED mode");
    check(std::fabs(dist.estimated_pi - kPi) < 0.01, "distributed 1M accuracy");

    // Progress reporting: monotonic, ends at the total, bounded in count.
    // Run repeatedly: the report order depends on thread scheduling, so a
    // single run can miss a monotonicity regression.
    for (int rep = 0; rep < 20; ++rep) {
        std::vector<std::uint64_t> seen;
        auto prog = run_monte_carlo(config(1'000'000, 42, 4, "MULTITHREADED"),
                                    [&seen](std::uint64_t done, std::uint64_t total) {
                                        check(total == 1'000'000, "progress reports the total");
                                        seen.push_back(done);
                                    });
        check(!seen.empty(), "progress callback is invoked");
        check(seen.back() == 1'000'000, "progress ends at exactly the total");
        check(seen.size() <= 25, "progress reports are bounded");
        bool monotonic = true;
        for (std::size_t i = 1; i < seen.size(); ++i) {
            if (seen[i] < seen[i - 1]) monotonic = false;
        }
        check(monotonic, "progress reports are monotonic");
        check(prog.samples == 1'000'000, "progress run still returns full result");
    }

    // Result serialization carries every field the task-result contract
    // requires, plus the mode and worker id.
    auto c = config(1'000'000, 42, 1, "SEQUENTIAL");
    std::string json = result_to_json(c, seq_a);
    check(json.find("\"type\":\"RESULT\"") != std::string::npos, "result json has type");
    check(json.find("\"jobId\":\"job-test\"") != std::string::npos, "result json has jobId");
    check(json.find("\"taskId\":\"task-test\"") != std::string::npos, "result json has taskId");
    check(json.find("\"samples\":1000000") != std::string::npos, "result json has samples");
    check(json.find("\"hits\":" + std::to_string(seq_a.hits)) != std::string::npos,
          "result json has hits");
    check(json.find("\"estimatedPi\":") != std::string::npos, "result json has estimatedPi");
    check(json.find("\"computeDurationMs\":") != std::string::npos,
          "result json has computeDurationMs");
    check(json.find("\"mode\":\"SEQUENTIAL\"") != std::string::npos, "result json has mode");
    check(json.find("\"workerId\":\"") != std::string::npos, "result json has workerId");

    std::string pjson = progress_to_json(c, 250000, 1000000);
    check(pjson ==
              "{\"type\":\"PROGRESS\",\"jobId\":\"job-test\",\"taskId\":\"task-test\","
              "\"completedSamples\":250000,\"totalSamples\":1000000}",
          "progress json matches the spec example shape");

    // Invalid input handling.
    check(throws_invalid_argument(
              [] { parse({"--job-id", "j", "--task-id", "t", "--samples", "10", "--seed", "abc"}); }),
          "rejects non-numeric seed");
    check(throws_invalid_argument(
              [] { parse({"--job-id", "j", "--task-id", "t", "--samples", "10", "--seed", "-1"}); }),
          "rejects negative seed");
    check(throws_invalid_argument(
              [] { parse({"--job-id", "j", "--task-id", "t", "--samples", "-5", "--seed", "1"}); }),
          "rejects negative samples");
    check(throws_invalid_argument(
              [] { parse({"--job-id", "j", "--task-id", "t", "--samples", "10", "--seed", "1",
                          "--threads", "0"}); }),
          "rejects zero threads");

    if (failures == 0) {
        std::cout << "all monte carlo tests passed\n";
        return 0;
    }
    std::cerr << failures << " test(s) failed\n";
    return 1;
}
