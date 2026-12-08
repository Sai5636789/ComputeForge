# syntax=docker/dockerfile:1
# Multi-stage build for the Rust orchestrator.
# Builder uses the official Rust image (multi-arch; ARM64 on the Mac).
FROM rust:1.83-bookworm AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

# Minimal runtime image.
FROM debian:bookworm-slim
RUN groupadd -r computeforge && useradd -r -g computeforge computeforge \
    && apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /build/target/release/computeforge-orchestrator /usr/local/bin/orchestrator
USER computeforge
ENTRYPOINT ["/usr/local/bin/orchestrator"]
