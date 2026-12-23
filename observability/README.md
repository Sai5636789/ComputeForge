# Observability (config only — nothing deployed)

- `prometheus/` scrape config (Kubernetes pod discovery for django/telemetry)
  and alert rules. Needs a Prometheus server with RBAC for pod discovery and
  `/metrics` endpoints on the services.
- `grafana/` provisioning + one dashboard JSON (request rate, 5xx, targets
  up, worker job completions). Import/provision into a real Grafana.
- `otel/otel-collector.yaml` OTLP -> Prometheus/debug pipelines.

## Paid / hosted vendors — blocked, config examples only

Datadog, Splunk, New Relic, and Grafana Cloud are **not integrated**: no
accounts, no API keys, no agents running, no data sent. The `.example` files
beside this README show the shape of an agent/HEC config with placeholder
keys so the wiring is documented, but they are inert until someone with an
account and budget fills them in. Do not describe ComputeForge as "monitored
by Datadog/Splunk" — it is not.
