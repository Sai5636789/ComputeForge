# Argo CD + Argo Rollouts (manifests only)

`application.yaml` syncs the Helm chart from this repo; `rollout.yaml` is a
canary strategy for Django gated by `analysis-template.yaml` (Prometheus
success-rate >= 95%). Neither Argo CD nor Rollouts is installed by this repo
and nothing here was applied to a live cluster. Install both controllers
first, create the `django-canary` Service, then apply.
