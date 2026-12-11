#!/usr/bin/env bash
# One-command local setup for a new machine (Mac).
# Checks the required tools, copies .env.example to .env if missing,
# and prints the next steps. Does not create a cluster, build images,
# or apply manifests — those are separate, deliberate steps.
# Safe to re-run; it never overwrites an existing .env.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

MISSING=0
for tool in docker kubectl k3d python3 node npm cargo cmake g++ dotnet; do
  if command -v "${tool}" >/dev/null 2>&1; then
    echo "ok  ${tool} $(${tool} --version 2>/dev/null | head -n 1)"
  else
    echo "MISSING ${tool}"
    MISSING=1
  fi
done

if [ "${MISSING}" -ne 0 ]; then
  echo "Install the missing tools first (Docker Desktop, kubectl, k3d,"
  echo "Python 3.12, Node 24, Rust, CMake + a C++ compiler, .NET 10 SDK),"
  echo "then re-run this script."
  exit 1
fi

if [ -f .env ]; then
  echo ".env already exists — leaving it untouched."
else
  cp .env.example .env
  echo "Created .env from .env.example."
  echo "Fill in real values (DJANGO_SECRET_KEY, JWT_SECRET_KEY, and the"
  echo "telemetry service-user password) before deploying anywhere shared."
  echo "The checked-in values are dev-only placeholders."
fi

echo
echo "Next steps:"
echo "  ./scripts/create-cluster.sh   # k3d single-node cluster"
echo "  ./scripts/build-images.sh     # build the 5 service images"
echo "  ./scripts/load-images.sh      # load them into the cluster"
echo "  ./scripts/deploy.sh           # apply manifests, wait for rollouts"
echo "  ./scripts/status.sh           # verify everything is up"
echo
echo "Or, without a cluster (fast local dev):"
echo "  docker compose -f infrastructure/docker-compose.yml up --build"
