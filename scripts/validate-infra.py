#!/usr/bin/env python3
"""Structural validation for infra/config added Dec 22.

Checks what can be checked without terraform/helm/kubectl binaries:
YAML/JSON parse, Terraform block balance + required resources, Helm
template delimiter balance, proto services, and honest-status labels.
Exits non-zero on any failure.
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
failures = []


def check(cond, msg):
    print(("ok  " if cond else "FAIL") + " " + msg)
    if not cond:
        failures.append(msg)


try:
    import yaml
except ImportError:
    print("PyYAML required: pip install pyyaml")
    sys.exit(2)

yaml_files = [
    ".gitlab-ci.yml",
    "infra/helm/computeforge/Chart.yaml",
    "infra/helm/computeforge/values.yaml",
    "infra/argocd/application.yaml",
    "infra/argocd/rollout.yaml",
    "infra/argocd/analysis-template.yaml",
    "infrastructure/kubernetes/hpa.yaml",
    "infrastructure/kubernetes/rbac.yaml",
    "infrastructure/kubernetes/networkpolicy.yaml",
    "observability/prometheus/prometheus.yml",
    "observability/prometheus/alerts.yml",
    "observability/grafana/provisioning/datasources.yml",
    "observability/grafana/provisioning/dashboards.yml",
    "observability/otel/otel-collector.yaml",
    "kafka/docker-compose.kafka.yml",
    "kafka/topics.yaml",
]
for rel in yaml_files:
    try:
        docs = list(yaml.safe_load_all((ROOT / rel).read_text()))
        check(all(d is not None for d in docs), f"yaml parses: {rel} ({len(docs)} docs)")
    except Exception as exc:  # noqa: BLE001
        check(False, f"yaml parses: {rel} ({exc})")

dash = json.loads((ROOT / "observability/grafana/dashboards/computeforge-overview.json").read_text())
check(dash["uid"] == "computeforge-overview" and len(dash["panels"]) >= 4,
      "grafana dashboard json has panels")

tf = "\n".join((ROOT / f"infra/terraform/{n}").read_text()
               for n in ["main.tf", "variables.tf", "outputs.tf", "versions.tf"])
for resource in ["aws_vpc", "aws_subnet", "aws_nat_gateway", "aws_eks_cluster",
                 "aws_eks_node_group", "aws_iam_role", "aws_iam_openid_connect_provider",
                 "aws_kms_key"]:
    check(f'resource "{resource}"' in tf, f"terraform declares {resource}")
check(tf.count("{") == tf.count("}"), "terraform braces balanced")
check("hashicorp/aws" in tf, "terraform pins aws provider")

for tpl in (ROOT / "infra/helm/computeforge/templates").glob("*.yaml"):
    text = tpl.read_text()
    check(text.count("{{") == text.count("}}"), f"helm delimiters balanced: {tpl.name}")

proto = (ROOT / "shared-contracts/grpc/computeforge.proto").read_text()
for token in ["service PricingService", "service OrderBookService"]:
    check(token in proto, f"proto declares {token}")

for rel, token in [
    ("infra/terraform/README.md", "never applied"),
    ("kafka/README.md", "not live"),
    ("observability/README.md", "not integrated"),
]:
    check(token in (ROOT / rel).read_text(), f"honest status label in {rel}")

jenkins = (ROOT / "Jenkinsfile").read_text()
check("pipeline {" in jenkins and "credentialsId" in jenkins,
      "Jenkinsfile declarative, credentials by id")

print(f"\n{'ALL CHECKS PASSED' if not failures else f'{len(failures)} FAILURES'}")
sys.exit(1 if failures else 0)
