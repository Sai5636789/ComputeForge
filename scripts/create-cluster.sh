#!/usr/bin/env bash
# Create the local single-node Kubernetes cluster with k3d.
# Requires Docker. Runs on the Mac; NOT runnable in the Linux VM used for
# development here (Docker is blocked there).
set -euo pipefail

CLUSTER_NAME="${CLUSTER_NAME:-computeforge}"
API_PORT="${API_PORT:-6443}"

if ! command -v k3d >/dev/null 2>&1; then
  echo "k3d is not installed. Install it first: https://k3d.io/stable/#installation" >&2
  exit 1
fi

if k3d cluster list | grep -q "^${CLUSTER_NAME} "; then
  echo "Cluster '${CLUSTER_NAME}' already exists."
  exit 0
fi

# Conservative budget for an 8 GB Mac: 2 agents, 4 GB each is overkill for
# day 1; a single server node with the default 1 agent is enough for the
# control plane + a few workers.
k3d cluster create "${CLUSTER_NAME}" \
  --api-port "${API_PORT}" \
  --agents 1 \
  --k3s-arg "--disable=traefik@server:0" \
  --wait

echo "Cluster '${CLUSTER_NAME}' is up. kubeconfig merged into ~/.kube/config."
kubectl cluster-info
