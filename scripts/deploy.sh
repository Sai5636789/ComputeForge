#!/usr/bin/env bash
# Apply the Kubernetes manifests and wait for the rollouts.
# Run from the repository root, after ./scripts/create-cluster.sh,
# ./scripts/build-images.sh and ./scripts/load-images.sh. Run on the
# Mac (needs kubectl + a cluster); NOT runnable in the Linux VM used
# for development here (Docker is blocked there).
#
# The Django Deployment runs migrations in an init container before
# the API starts. The django-consumer Deployment applies orchestrator
# events to the database; without it, jobs never complete.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

if ! command -v kubectl >/dev/null 2>&1; then
  echo "kubectl is not installed." >&2
  exit 1
fi

echo "==> Applying manifests"
kubectl apply -k infrastructure/kubernetes

echo "==> Waiting for rollouts"
kubectl -n computeforge-system rollout status statefulset/postgres --timeout=120s
kubectl -n computeforge-system rollout status statefulset/nats --timeout=120s
kubectl -n computeforge-system rollout status deployment/django --timeout=180s
kubectl -n computeforge-system rollout status deployment/django-consumer --timeout=120s
kubectl -n computeforge-system rollout status deployment/orchestrator --timeout=120s
kubectl -n computeforge-system rollout status deployment/telemetry --timeout=120s
kubectl -n computeforge-system rollout status deployment/frontend --timeout=180s

echo "Done. Port-forward the API and UI:"
echo "  kubectl -n computeforge-system port-forward svc/django 8000:8000"
echo "  kubectl -n computeforge-system port-forward svc/frontend 3000:3000"
echo "Check status with: ./scripts/status.sh"
