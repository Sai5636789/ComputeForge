// ComputeForge C++ worker.
//
// Validates its execution configuration, runs one Monte Carlo partition,
// and emits newline-delimited JSON records on stdout:
//
//   CONFIG   — the validated execution configuration (one line)
//   PROGRESS — bounded progress reports (at most ~21 lines per task)
//   RESULT   — the final numerical result (one line)
//
// Diagnostics go to stderr. Exit codes: 0 on success, 2 on invalid
// arguments, 1 on any other failure. The orchestrator reads the RESULT
// record from the pod log and aggregates raw hit/sample counts.

#include <iostream>
#include <stdexcept>

#include "execution/config.hpp"
#include "montecarlo/monte_carlo.hpp"

int main(int argc, char** argv) {
    try {
        computeforge::WorkerConfig config = computeforge::parse_args(argc, argv);
        std::cout << computeforge::config_to_json(config) << '\n' << std::flush;

        computeforge::MonteCarloResult result = computeforge::run_monte_carlo(
            config, [&config](std::uint64_t completed, std::uint64_t total) {
                std::cout << computeforge::progress_to_json(config, completed, total) << '\n'
                          << std::flush;
            });

        std::cout << computeforge::result_to_json(config, result) << '\n' << std::flush;
        return 0;
    } catch (const std::invalid_argument& err) {
        std::cerr << "error: " << err.what() << '\n';
        return 2;
    } catch (const std::exception& err) {
        std::cerr << "error: " << err.what() << '\n';
        return 1;
    }
}
