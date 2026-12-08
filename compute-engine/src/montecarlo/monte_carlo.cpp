#include "montecarlo/monte_carlo.hpp"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <mutex>
#include <stdexcept>

#include <omp.h>
#include <unistd.h>

#include "montecarlo/json.hpp"
#include "montecarlo/rng.hpp"

namespace computeforge {

namespace {

// Host name identifies the worker; inside Kubernetes this is the pod name.
std::string detect_worker_id() {
    char buf[256];
    if (::gethostname(buf, sizeof(buf)) == 0 && buf[0] != '\0') {
        return buf;
    }
    return "unknown";
}

// One thread's share of the samples. The first `remainder` threads draw one
// extra sample so the shares sum to exactly `total` — no sample is lost or
// duplicated across threads.
std::uint64_t thread_share(std::uint64_t total, int threads, int index) {
    std::uint64_t base = total / static_cast<std::uint64_t>(threads);
    std::uint64_t remainder = total % static_cast<std::uint64_t>(threads);
    return base + (static_cast<std::uint64_t>(index) < remainder ? 1 : 0);
}

}  // namespace

MonteCarloResult run_monte_carlo(const WorkerConfig& config, ProgressCallback progress) {
    const std::uint64_t total = config.samples;
    const int threads = config.threads;

    // Bounded progress: at most one callback per 5% of the work (20 total),
    // plus the final 100% report. The callback runs under a mutex so stdout
    // lines can never interleave. The `done > reported` guard matters:
    // fetch_add order is not lock-acquisition order, so a thread can hold
    // an older `done` than the watermark — reporting it would make the
    // stream non-monotonic. Older values are simply skipped; the thread
    // holding done == total always advances the watermark, so the final
    // 100% report is guaranteed.
    const std::uint64_t threshold = std::max<std::uint64_t>(total / 20, 1);
    std::atomic<std::uint64_t> completed{0};
    std::mutex report_mutex;
    std::uint64_t reported = 0;
    auto maybe_report = [&](std::uint64_t done) {
        std::lock_guard<std::mutex> lock(report_mutex);
        if (done > reported && (done - reported >= threshold || done == total)) {
            if (progress) {
                progress(done, total);
            }
            reported = done;
        }
    };

    std::uint64_t hits = 0;
    const auto start = std::chrono::steady_clock::now();

#pragma omp parallel num_threads(threads) reduction(+ : hits)
    {
        const int index = omp_get_thread_num();
        const std::uint64_t share = thread_share(total, threads, index);
        SplitMix64 rng(stream_seed(config.seed, static_cast<std::uint64_t>(index)));

        // Process the share in sub-chunks so progress stays bounded and
        // regular even when one thread owns a large share.
        const std::uint64_t chunk = std::max<std::uint64_t>(share / 8, 1);
        std::uint64_t remaining = share;
        while (remaining > 0) {
            const std::uint64_t n = std::min(chunk, remaining);
            std::uint64_t local_hits = 0;
            for (std::uint64_t i = 0; i < n; ++i) {
                const double x = rng.next_double();
                const double y = rng.next_double();
                if (x * x + y * y <= 1.0) {
                    ++local_hits;
                }
            }
            hits += local_hits;
            remaining -= n;
            maybe_report(completed.fetch_add(n) + n);
        }
    }

    const auto end = std::chrono::steady_clock::now();
    // Round (not truncate) to whole milliseconds: sub-millisecond tasks
    // must report 1 ms rather than a misleading 0.
    const std::uint64_t duration_ms = static_cast<std::uint64_t>(
        std::chrono::duration<double, std::milli>(end - start).count() + 0.5);

    MonteCarloResult result;
    result.samples = total;
    result.hits = hits;
    result.estimated_pi = 4.0 * static_cast<double>(hits) / static_cast<double>(total);
    result.absolute_error = std::fabs(result.estimated_pi - kReferencePi);
    result.compute_duration_ms = duration_ms;
    result.worker_id = detect_worker_id();
    result.mode = config.mode;
    return result;
}

std::string result_to_json(const WorkerConfig& config, const MonteCarloResult& result) {
    return std::string("{\"type\":\"RESULT\",\"jobId\":\"") + json_escape(config.job_id) +
           "\",\"taskId\":\"" + json_escape(config.task_id) +
           "\",\"samples\":" + std::to_string(result.samples) +
           ",\"hits\":" + std::to_string(result.hits) +
           ",\"estimatedPi\":" + json_double(result.estimated_pi) +
           ",\"absoluteError\":" + json_double(result.absolute_error) +
           ",\"computeDurationMs\":" + std::to_string(result.compute_duration_ms) +
           ",\"mode\":\"" + json_escape(result.mode) +
           "\",\"workerId\":\"" + json_escape(result.worker_id) + "\"}";
}

std::string progress_to_json(const WorkerConfig& config, std::uint64_t completed,
                             std::uint64_t total) {
    return std::string("{\"type\":\"PROGRESS\",\"jobId\":\"") + json_escape(config.job_id) +
           "\",\"taskId\":\"" + json_escape(config.task_id) +
           "\",\"completedSamples\":" + std::to_string(completed) +
           ",\"totalSamples\":" + std::to_string(total) + "}";
}

}  // namespace computeforge
