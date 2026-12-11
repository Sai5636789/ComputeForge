#!/usr/bin/env bash
# Load locally built images into the k3d cluster (k3d uses its own
# container runtime; a local `docker build` alone does not make an image
# visible inside the cluster). Run from the repository root, after
# ./scripts/build-images.sh. Run on the Mac (needs Docker + k3d).
set -euo pipefail

CLUSTER_NAME="${CLUSTER_NAME:-computeforge}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

if ! command -v k3d >/dev/null 2>&1; then
  echo "k3d is not installed. Install it first: https://k3d.io/stable/#installation" >&2
  exit 1
fi

# Keep in sync with scripts/build-images.sh.
IMAGES=(
  "computeforge/api-gateway:latest"
  "computeforge/orchestrator:latest"
  "computeforge/worker:latest"
  "computeforge/telemetry:latest"
  "computeforge/frontend:latest"
)

for image in "${IMAGES[@]}"; do
  echo "==> Loading ${image} into cluster ${CLUSTER_NAME}"
  k3d image import "${image}" -c "${CLUSTER_NAME}"
done

echo "Done. Deploy next:"
echo "  ./scripts/deploy.sh"
