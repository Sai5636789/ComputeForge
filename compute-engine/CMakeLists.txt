cmake_minimum_required(VERSION 3.28)
project(computeforge_worker VERSION 0.1.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

# The worker's whole job is arithmetic throughput, and the hot loop is a
# serial splitmix64 chain: on this machine -march=native is worth ~5x
# (10M samples: ~36 ms portable -O3 vs ~7 ms native, measured Dec 2026).
# The worker image is always built on the machine that runs it (Docker
# multi-stage build on the Mac), so native tuning is safe here; it is NOT
# suitable for a binary distributed to unknown machines. Disable with
# -DCOMPUTE_WORKER_NATIVE_ARCH=OFF for a portable build.
option(COMPUTE_WORKER_NATIVE_ARCH "Compile with -march=native for the build machine" ON)
if(COMPUTE_WORKER_NATIVE_ARCH)
  include(CheckCXXCompilerFlag)
  check_cxx_compiler_flag("-march=native" HAVE_MARCH_NATIVE)
  if(HAVE_MARCH_NATIVE)
    add_compile_options(-march=native)
  endif()
endif()

find_package(OpenMP REQUIRED)

add_executable(compute_worker
  src/main.cpp
  src/execution/config.cpp
  src/montecarlo/json.cpp
  src/montecarlo/monte_carlo.cpp
)
target_include_directories(compute_worker PRIVATE include)
target_link_libraries(compute_worker PRIVATE OpenMP::OpenMP_CXX)

enable_testing()
add_executable(config_tests tests/config_tests.cpp src/execution/config.cpp)
target_include_directories(config_tests PRIVATE include)
add_test(NAME config_tests COMMAND config_tests)

add_executable(monte_carlo_tests
  tests/monte_carlo_tests.cpp
  src/execution/config.cpp
  src/montecarlo/json.cpp
  src/montecarlo/monte_carlo.cpp
)
target_include_directories(monte_carlo_tests PRIVATE include)
target_link_libraries(monte_carlo_tests PRIVATE OpenMP::OpenMP_CXX)
add_test(NAME monte_carlo_tests COMMAND monte_carlo_tests)
