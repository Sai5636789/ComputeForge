# syntax=docker/dockerfile:1
# Multi-stage build for the C++ worker.
# Builder uses the official GCC image (multi-arch; ARM64 on the Mac).
FROM gcc:13-bookworm AS builder
WORKDIR /build
COPY CMakeLists.txt ./
COPY include ./include
COPY src ./src
COPY tests ./tests
RUN cmake -S . -B build -DCMAKE_BUILD_TYPE=Release \
    && cmake --build build -j"$(nproc)" \
    && ctest --test-dir build --output-on-failure

# Minimal runtime image with the OpenMP runtime.
FROM debian:bookworm-slim
RUN groupadd -r computeforge && useradd -r -g computeforge computeforge \
    && apt-get update && apt-get install -y --no-install-recommends libgomp1 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /build/build/compute_worker /usr/local/bin/compute_worker
USER computeforge
ENTRYPOINT ["/usr/local/bin/compute_worker"]
