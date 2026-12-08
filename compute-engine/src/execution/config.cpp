#include "execution/config.hpp"

#include <stdexcept>

namespace computeforge {

namespace {
std::string require_value(int argc, char** argv, int& i, const std::string& flag) {
    if (i + 1 >= argc) {
        throw std::invalid_argument("missing value for " + flag);
    }
    return argv[++i];
}

std::uint64_t parse_u64(const std::string& value, const std::string& flag) {
    // std::stoull accepts a leading '-' and wraps; reject negatives outright
    // so "--samples -1" and "--seed -1" fail instead of silently wrapping.
    if (!value.empty() && value[0] == '-') {
        throw std::invalid_argument("invalid integer for " + flag + ": " + value);
    }
    try {
        size_t used = 0;
        unsigned long long parsed = std::stoull(value, &used);
        if (used != value.size()) {
            throw std::invalid_argument("invalid integer for " + flag + ": " + value);
        }
        return static_cast<std::uint64_t>(parsed);
    } catch (const std::invalid_argument&) {
        throw std::invalid_argument("invalid integer for " + flag + ": " + value);
    } catch (const std::out_of_range&) {
        throw std::invalid_argument("integer out of range for " + flag + ": " + value);
    }
}

int parse_int(const std::string& value, const std::string& flag) {
    try {
        size_t used = 0;
        int parsed = std::stoi(value, &used);
        if (used != value.size()) {
            throw std::invalid_argument("invalid integer for " + flag + ": " + value);
        }
        return parsed;
    } catch (const std::invalid_argument&) {
        throw std::invalid_argument("invalid integer for " + flag + ": " + value);
    } catch (const std::out_of_range&) {
        throw std::invalid_argument("integer out of range for " + flag + ": " + value);
    }
}
}  // namespace

WorkerConfig parse_args(int argc, char** argv) {
    WorkerConfig config;
    for (int i = 1; i < argc; ++i) {
        std::string flag = argv[i];
        if (flag == "--job-id") {
            config.job_id = require_value(argc, argv, i, flag);
        } else if (flag == "--task-id") {
            config.task_id = require_value(argc, argv, i, flag);
        } else if (flag == "--samples") {
            config.samples = parse_u64(require_value(argc, argv, i, flag), flag);
        } else if (flag == "--seed") {
            config.seed = parse_u64(require_value(argc, argv, i, flag), flag);
        } else if (flag == "--partition-index") {
            config.partition_index = parse_int(require_value(argc, argv, i, flag), flag);
        } else if (flag == "--threads") {
            config.threads = parse_int(require_value(argc, argv, i, flag), flag);
        } else if (flag == "--mode") {
            config.mode = require_value(argc, argv, i, flag);
        } else if (flag == "--help" || flag == "-h") {
            throw std::invalid_argument(
                "usage: compute_worker --job-id UUID --task-id UUID --samples N "
                "--seed N [--partition-index N] [--threads N] [--mode MODE]");
        } else {
            throw std::invalid_argument("unknown argument: " + flag);
        }
    }
    validate_config(config);
    return config;
}

void validate_config(const WorkerConfig& config) {
    if (config.job_id.empty()) {
        throw std::invalid_argument("--job-id is required");
    }
    if (config.task_id.empty()) {
        throw std::invalid_argument("--task-id is required");
    }
    if (config.samples == 0) {
        throw std::invalid_argument("--samples must be >= 1");
    }
    if (config.samples > 1'000'000'000ULL) {
        throw std::invalid_argument("--samples must be <= 1000000000");
    }
    if (config.partition_index < 0) {
        throw std::invalid_argument("--partition-index must be >= 0");
    }
    if (config.mode != "SEQUENTIAL" && config.mode != "MULTITHREADED" &&
        config.mode != "DISTRIBUTED") {
        throw std::invalid_argument("--mode must be SEQUENTIAL, MULTITHREADED, or DISTRIBUTED");
    }
    if (config.threads < 1 || config.threads > 16) {
        throw std::invalid_argument("--threads must be between 1 and 16");
    }
    if (config.mode == "SEQUENTIAL" && config.threads != 1) {
        throw std::invalid_argument("SEQUENTIAL mode requires --threads 1");
    }
}

std::string config_to_json(const WorkerConfig& config) {
    return std::string("{\"type\":\"CONFIG\",\"jobId\":\"") + config.job_id +
           "\",\"taskId\":\"" + config.task_id +
           "\",\"samples\":" + std::to_string(config.samples) +
           ",\"seed\":" + std::to_string(config.seed) +
           ",\"partitionIndex\":" + std::to_string(config.partition_index) +
           ",\"threads\":" + std::to_string(config.threads) +
           ",\"mode\":\"" + config.mode + "\"}";
}

}  // namespace computeforge
