// Tests for worker config parsing and validation.

#include <cassert>
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>

#include "execution/config.hpp"

namespace {

computeforge::WorkerConfig parse(std::vector<std::string> args) {
    std::vector<char*> argv;
    argv.push_back(const_cast<char*>("compute_worker"));
    for (auto& arg : args) {
        argv.push_back(const_cast<char*>(arg.data()));
    }
    return computeforge::parse_args(static_cast<int>(argv.size()), argv.data());
}

int failures = 0;

void check(bool condition, const std::string& name) {
    if (!condition) {
        std::cerr << "FAIL: " << name << '\n';
        ++failures;
    }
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
    auto good = parse({"--job-id", "job-1", "--task-id", "task-1", "--samples", "1000",
                       "--seed", "42", "--partition-index", "2", "--threads", "4",
                       "--mode", "DISTRIBUTED"});
    check(good.samples == 1000, "parses samples");
    check(good.seed == 42, "parses seed");
    check(good.partition_index == 2, "parses partition index");
    check(good.threads == 4, "parses threads");
    check(good.mode == "DISTRIBUTED", "parses mode");
    check(computeforge::config_to_json(good).find("\"samples\":1000") != std::string::npos,
          "json output carries samples");

    check(throws_invalid_argument([] {
              parse({"--task-id", "t", "--samples", "10", "--seed", "1"});
          }),
          "rejects missing job-id");
    check(throws_invalid_argument([] {
              parse({"--job-id", "j", "--task-id", "t", "--samples", "0", "--seed", "1"});
          }),
          "rejects zero samples");
    check(throws_invalid_argument([] {
              parse({"--job-id", "j", "--task-id", "t", "--samples", "1000000001", "--seed", "1"});
          }),
          "rejects samples above the limit");
    check(throws_invalid_argument([] {
              parse({"--job-id", "j", "--task-id", "t", "--samples", "10", "--seed", "1",
                     "--threads", "17"});
          }),
          "rejects threads above the limit");
    check(throws_invalid_argument([] {
              parse({"--job-id", "j", "--task-id", "t", "--samples", "10", "--seed", "1",
                     "--mode", "SEQUENTIAL", "--threads", "2"});
          }),
          "rejects sequential mode with threads > 1");
    check(throws_invalid_argument([] {
              parse({"--job-id", "j", "--task-id", "t", "--samples", "10", "--seed", "1",
                     "--mode", "BOGUS"});
          }),
          "rejects unknown mode");
    check(throws_invalid_argument([] {
              parse({"--job-id", "j", "--task-id", "t", "--samples", "10", "--seed", "1",
                     "--bogus", "1"});
          }),
          "rejects unknown argument");

    if (failures == 0) {
        std::cout << "all config tests passed\n";
        return 0;
    }
    std::cerr << failures << " test(s) failed\n";
    return 1;
}
