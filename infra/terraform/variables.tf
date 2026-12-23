variable "aws_region" { type = string, default = "us-east-1" }
variable "cluster_name" { type = string, default = "computeforge" }
variable "kubernetes_version" { type = string, default = "1.30" }
variable "vpc_cidr" { type = string, default = "10.40.0.0/16" }
variable "az_count" { type = number, default = 2 }
variable "node_instance_types" { type = list(string), default = ["t3.large"] }
variable "node_desired_size" { type = number, default = 2 }
variable "node_min_size" { type = number, default = 1 }
variable "node_max_size" { type = number, default = 5 }
variable "enable_nat_gateway" {
  type        = bool
  default     = true
  description = "Private subnets need NAT for image pulls unless VPC endpoints are added."
}
variable "tags" {
  type    = map(string)
  default = { Project = "computeforge", ManagedBy = "terraform" }
}
