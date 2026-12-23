# Helm chart

```bash
helm lint infra/helm/computeforge
helm template computeforge infra/helm/computeforge | kubectl apply --dry-run=client -f -
helm upgrade --install computeforge infra/helm/computeforge -n computeforge-system
```

Renders Deployments/Services/HPAs for django (8000), telemetry (5000), and
frontend (3000), a shared service account (IRSA annotation via values), and an
optional default-deny NetworkPolicy. Config/Secret wiring stays with the
kustomize manifests under `infrastructure/kubernetes/` until those values are
folded into the chart. Not rendered against a live cluster here; validate with
`helm lint`/`helm template` where Helm is installed.
