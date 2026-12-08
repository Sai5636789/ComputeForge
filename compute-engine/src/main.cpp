// ComputeForge C++ worker.
//
// Day 1: validates its execution configuration and reports it as one
// structured JSON line. The Monte Carlo computation lands in the
// computation-engine milestone; this binary already enforces the input
// contract so the orchestrator can rely on it.

#include <iostream>
#include <stdexcept>

#include "execution/config.hpp"

int main(int argc, char** argv) {
    try {
        computeforge::WorkerConfig config = computeforge::parse_args(argc, argv);
        std::cout << computeforge::config_to_json(config) << '\n';
        return 0;
    } catch (const std::invalid_argument& err) {
        std::cerr << "error: " << err.what() << '\n';
        return 2;
    }
}
