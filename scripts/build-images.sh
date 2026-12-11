#!/usr/bin/env bash
# Build all ComputeForge service images for the local architecture.
# Run from the repository root. Run on the Mac (needs Docker); NOT
# runnable in the Linux VM used for development here (Docker is blocked
# there). Images are built for the machine that runs them (ARM64 on the
# Mac); do not use x86 emulation unless unavoidable.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

if ! command -v docker >/dev/null 2>&1; then
  echo "docker is not installed. Install Docker Desktop first." >&2
  exit 1
fi

# Keep the list in sync with scripts/load-images.sh and the manifests
# under infrastructure/kubernetes (image: computeforge/<name>:latest).
IMAGES=(
  "computeforge/api-gateway:latest api-gateway"
  "computeforge/orchestrator:latest orchestrator"
  "computeforge/worker:latest compute-engine"
  "computeforge/telemetry:latest telemetry-service"
  "computeforge/frontend:latest frontend"
)

for entry in "${IMAGES[@]}"; do
  image="${entry%% *}"
  context="${entry##* }"
  echo "==> Building ${image} from ${context}/"
  docker build -t "${image}" "${context}"
done

echo "Done. Load them into the cluster next:"
echo "  ./scripts/load-images.sh"
