cmake_minimum_required(VERSION 3.28)
project(computeforge_worker VERSION 0.1.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

find_package(OpenMP REQUIRED)

add_executable(compute_worker
  src/main.cpp
  src/execution/config.cpp
)
target_include_directories(compute_worker PRIVATE include)
target_link_libraries(compute_worker PRIVATE OpenMP::OpenMP_CXX)

enable_testing()
add_executable(config_tests tests/config_tests.cpp src/execution/config.cpp)
target_include_directories(config_tests PRIVATE include)
add_test(NAME config_tests COMMAND config_tests)
