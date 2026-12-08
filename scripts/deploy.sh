#!/usr/bin/env bash
# Build the service images and load them into the k3d cluster, then apply
# the manifests. Run from the repository root.
set -euo pipefail

CLUSTER_NAME="${CLUSTER_NAME:-computeforge}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

if ! command -v k3d >/dev/null 2>&1; then
  echo "k3d is not installed. Install it first: https://k3d.io/stable/#installation" >&2
  exit 1
fi

IMAGES=(
  "computeforge/api-gateway:latest api-gateway"
  "computeforge/orchestrator:latest orchestrator"
  "computeforge/worker:latest compute-engine"
  "computeforge/frontend:latest frontend"
)

for entry in "${IMAGES[@]}"; do
  image="${entry%% *}"
  context="${entry##* }"
  echo "==> Building ${image} from ${context}/"
  docker build -t "${image}" "${context}"
  echo "==> Loading ${image} into cluster ${CLUSTER_NAME}"
  k3d image import "${image}" -c "${CLUSTER_NAME}"
done

echo "==> Applying manifests"
kubectl apply -k infrastructure/kubernetes

echo "==> Waiting for rollouts"
kubectl -n computeforge-system rollout status statefulset/postgres --timeout=120s
kubectl -n computeforge-system rollout status statefulset/nats --timeout=120s
kubectl -n computeforge-system rollout status deployment/django --timeout=180s
kubectl -n computeforge-system rollout status deployment/orchestrator --timeout=120s
kubectl -n computeforge-system rollout status deployment/frontend --timeout=180s

echo "Done. Port-forward the API and UI:"
echo "  kubectl -n computeforge-system port-forward svc/django 8000:8000"
echo "  kubectl -n computeforge-system port-forward svc/frontend 3000:3000"
