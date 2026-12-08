#pragma once

#include <cstdint>
#include <string>

namespace computeforge {

/// Validated worker execution configuration.
/// Parsed from command-line arguments; invalid input is rejected with a
/// descriptive error before any computation starts.
struct WorkerConfig {
    std::string job_id;
    std::string task_id;
    std::uint64_t samples = 0;
    std::uint64_t seed = 0;
    int partition_index = 0;
    int threads = 1;
    std::string mode = "SEQUENTIAL";  // SEQUENTIAL | MULTITHREADED | DISTRIBUTED
};

/// Parse argc/argv into a WorkerConfig.
/// @throws std::invalid_argument on missing or invalid values.
WorkerConfig parse_args(int argc, char** argv);

/// Validate a parsed config (ranges, mode/thread consistency).
/// @throws std::invalid_argument with a descriptive message.
void validate_config(const WorkerConfig& config);

/// Serialize the validated config as one JSON object line.
std::string config_to_json(const WorkerConfig& config);

}  // namespace computeforge
