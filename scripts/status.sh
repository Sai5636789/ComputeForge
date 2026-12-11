#!/usr/bin/env bash
# Show the health of the whole ComputeForge stack.
# Works in two modes: against a live cluster (kubectl) and against the
# local no-cluster dev stack (localhost ports). A missing cluster is
# reported, not an error — the local stack is the expected state on
# this Linux VM, where Docker is blocked and no cluster can run.
set -uo pipefail

echo "== Kubernetes (if a cluster is configured) =="
if kubectl cluster-info >/dev/null 2>&1; then
  kubectl -n computeforge-system get deployments,statefulsets,services,pods 2>&1
  echo
  kubectl -n computeforge-workers get jobs,pods 2>&1
else
  echo "no cluster reachable (kubectl cluster-info failed) — expected"
  echo "on the Linux dev VM; the cluster path is for the Mac."
fi

echo
echo "== Local services (localhost) =="
check() { # name url
  local body
  if body="$(curl -sf -m 3 "$2" 2>/dev/null)"; then
    echo "up    $1 ($2) $body" | head -c 200; echo
  else
    echo "down  $1 ($2)"
  fi
}
check "django"    "http://127.0.0.1:8000/health"
check "telemetry" "http://127.0.0.1:5000/health"
check "orchestrator" "http://127.0.0.1:8081/health"
check "frontend"  "http://127.0.0.1:3000/"
check "nats"      "http://127.0.0.1:8222/healthz"
