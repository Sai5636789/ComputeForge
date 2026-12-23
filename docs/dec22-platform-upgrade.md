# Dec 22 platform upgrade: what is real, what is config, what is blocked

## Verified locally (ran here, 2026-12-22)

- **Quant engine (C++20)** — Black-Scholes + Greeks, antithetic Monte Carlo,
  price-time-priority order book. `quant_tests: all passed` (textbook
  S=K=100 call 10.4506 / put 5.5735, put-call parity, finite-difference
  Greeks, MC within 4 SE of closed form, matching/cancel/market orders).
- **Benchmark (authoring VM, host-local numbers)** — 1,000,000 Black-Scholes
  pricings in 114.7 ms (~8.72M/sec); 1,000,000 Monte Carlo paths in 33.5 ms
  (price 10.4463, SE 0.0104); 400,000 order-book orders in 24.9 ms
  (200,000 trades).
- **gRPC contract + Python stub** — `computeforge.proto` (PricingService,
  OrderBookService); stdlib-only reference implementation, 3 tests passed
  (same textbook values as C++). No grpcio/server deployed.
- **Config validation** — `scripts/validate-infra.py`: all checks passed
  (16 YAML files parse, Grafana JSON, Terraform resources/brace balance,
  Helm delimiter balance, proto services, honest-status labels).

## Configuration only (written, not applied/deployed)

- `infra/terraform/` — AWS VPC (2 AZ, public/private, NAT), EKS + managed
  node group, IAM roles + IRSA/OIDC, KMS secrets encryption. **Never
  applied; no live EKS cluster.** terraform/helm/kubectl binaries were not
  available in the authoring environment, so `terraform validate`/`fmt` and
  `helm lint`/`template` still need a run where those CLIs exist.
- `infra/helm/computeforge/` — chart for django/telemetry/frontend with
  HPA, service account (IRSA annotation), NetworkPolicy.
- `infra/argocd/` — Argo CD Application + Rollouts canary + Prometheus
  analysis gate. Controllers not installed; nothing applied.
- `infrastructure/kubernetes/{hpa,rbac,networkpolicy}.yaml` — plain
  manifests; NetworkPolicy needs an enforcing CNI.
- `observability/` — Prometheus scrape/alerts, Grafana provisioning +
  dashboard, OTEL collector config. No server deployed, no data flowing.
- `Jenkinsfile`, `.gitlab-ci.yml` — CI mirrors; no Jenkins/GitLab runner
  executed them. `.github/workflows/ci.yml` already exists in the repo and
  is maintained locally (excluded from connector pushes; add/edit by hand).
- `kafka/` — compose + topic layout sketch. Events still run on NATS
  JetStream; no broker started, no producer/consumer code.

## Blocked (needs accounts, money, or a live cluster)

- Datadog / Splunk / New Relic / Grafana Cloud: no accounts or keys;
  `.example` configs only, nothing sent. Not integrated.
- Live EKS/AWS apply, MSK/Confluent Kafka, Argo CD/Rollouts controllers,
  Prometheus/Grafana servers: need cloud account + budget or a cluster.
- gRPC server deployment: needs grpcio install + a host to run it.
