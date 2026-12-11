#!/usr/bin/env bash
# Tear down local ComputeForge resources.
#
# DANGER: deleting the k3d cluster destroys the cluster, but the
# PostgreSQL and NATS data live on PersistentVolumeClaims inside it —
# deleting the cluster deletes that data too. This script therefore
# asks for explicit confirmation before deleting anything, and never
# touches unrelated clusters, namespaces, or volumes.
#
# Usage:
#   ./scripts/cleanup.sh            # delete the k3d cluster (asks first)
#   ./scripts/cleanup.sh --compose  # `docker compose down` (asks first;
#                                   # volumes are kept unless --volumes)
#   ./scripts/cleanup.sh --compose --volumes   # also delete Compose volumes
set -euo pipefail

CLUSTER_NAME="${CLUSTER_NAME:-computeforge}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

confirm() { # prompt
  printf '%s [y/N] ' "$1"
  read -r answer
  [ "${answer}" = "y" ] || [ "${answer}" = "Y" ]
}

if [ "${1:-}" = "--compose" ]; then
  echo "This runs: docker compose -f infrastructure/docker-compose.yml down"
  if [ "${2:-}" = "--volumes" ]; then
    echo "WITH --volumes: the postgres-data and nats-data volumes WILL"
    echo "be deleted. All local job history and JetStream data will be lost."
  else
    echo "Volumes are KEPT (job history and JetStream data survive)."
  fi
  confirm "Continue?" || { echo "Aborted. Nothing was deleted."; exit 0; }
  if [ "${2:-}" = "--volumes" ]; then
    docker compose -f infrastructure/docker-compose.yml down --volumes
  else
    docker compose -f infrastructure/docker-compose.yml down
  fi
  echo "Compose stack stopped."
  exit 0
fi

echo "This deletes the k3d cluster '${CLUSTER_NAME}'."
echo "The PostgreSQL and NATS PersistentVolumeClaims live inside it,"
echo "so all cluster job history and JetStream data will be lost."
echo "Unrelated clusters and namespaces are NOT touched."
confirm "Delete cluster '${CLUSTER_NAME}'?" || {
  echo "Aborted. Nothing was deleted."
  exit 0
}
k3d cluster delete "${CLUSTER_NAME}"
echo "Cluster '${CLUSTER_NAME}' deleted."
