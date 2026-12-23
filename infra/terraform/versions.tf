terraform {
  required_version = ">= 1.6.0"
  required_providers {
    aws = { source = "hashicorp/aws", version = "~> 5.0" }
    tls = { source = "hashicorp/tls", version = "~> 4.0" }
  }
  # Remote state is intentionally not configured here: pick an S3 backend
  # with DynamoDB locking per environment before the first real apply.
}
provider "aws" { region = var.aws_region }
