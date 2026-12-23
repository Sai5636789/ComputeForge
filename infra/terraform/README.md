# Terraform: AWS VPC / EKS / IAM (configuration only, not applied)

Self-contained resources (no external modules): VPC across 2 AZs with
public/private subnets, IGW, single NAT gateway, route tables; EKS cluster
with KMS-encrypted secrets and control-plane logging; managed node group in
private subnets; IAM roles for control plane and nodes; OIDC provider plus an
example IRSA role scoped to the `orchestrator` service account.

**Status: never applied.** No live EKS cluster exists from this code, and no
AWS account was touched. Applying creates billable resources (EKS control
plane ~$73/mo, NAT gateway, EC2 nodes) — review `terraform plan` output and
cost first, configure an S3+DynamoDB remote backend, and restrict
`endpoint_public_access` / add `public_access_cidrs` before any real use.

```bash
cd infra/terraform
cp terraform.tfvars.example terraform.tfvars
terraform init && terraform fmt -check && terraform validate
terraform plan   # review; apply only with a real account and budget
```

Local verification done in this repo: `scripts/validate-infra.py` structural
checks (terraform binary was not available in the authoring environment, so
`terraform validate` itself still needs a run where the CLI is installed).
