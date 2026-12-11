# Kubernetes deployment reference

How ComputeForge runs on a local single-node Kubernetes cluster
(k3d or kind), what every manifest does, and how to deploy it.
All manifests live under `infrastructure/kubernetes/` and are
applied as one Kustomize overlay.

> **Verification status — read first.** There is no live cluster in
> the Linux development VM: Docker is blocked there
> (`setns: operation not permitted`), so k3d/kind cannot create a
> cluster. Everything in this document about cluster behaviour is
> **UNVERIFIED / Mac-side**: cluster creation, image loading, pod
> startup, rollout waits, Job execution, and probe behaviour have
> never run against a real API server. What *has* been verified here:
> `kubectl kustomize` renders 22 resources cleanly, and a structural
> check passes on apiVersion/kind, selectors, containers, resources,
> ports, and RBAC rules. Server-side validation needs a live cluster.

## Namespaces

Two namespaces, both created by `infrastructure/kubernetes/namespaces.yaml`:

| Namespace | Purpose |
| --- | --- |
| `computeforge-system` | The platform itself: PostgreSQL, NATS, Django API, Django consumer, Rust orchestrator, telemetry service, frontend |
| `computeforge-workers` | Worker Jobs only. Nothing else runs here. The orchestrator creates C++ worker Jobs in this namespace and nowhere else |

Every manifest carries the label `app.kubernetes.io/part-of: computeforge`
(applied by the kustomization's common labels, `includeSelectors: true`).

## Workloads

All seven workloads live in `computeforge-system` except the worker
Jobs, which the orchestrator creates in `computeforge-workers`.

### PostgreSQL — StatefulSet `postgres` (`postgres.yaml`)

- Image `postgres:16-alpine`, 1 replica, `serviceName: postgres`.
- Data on a PVC (`postgres-data`, 1 Gi, `ReadWriteOnce`, default
  storage class) via `volumeClaimTemplates`, so data survives pod
  restarts. `PGDATA` is `/var/lib/postgresql/data/pgdata`.
- Credentials come from the `postgres-credentials` Secret
  (`POSTGRES_USER` / `POSTGRES_PASSWORD` / `POSTGRES_DB`), never
  from the manifest. The values in the manifest are dev-only
  placeholders — replace them before any shared deployment.
- Resources: requests 250m CPU / 256 Mi, limits 500m / 512 Mi.
- Probes: `pg_isready -U computeforge -d computeforge` for both
  readiness (delay 5s, period 5s) and liveness (delay 15s, period 10s).
- Security context: pod runs as uid/gid 999 (`postgres` in the
  official image) with `fsGroup: 999`, `seccompProfile:
  RuntimeDefault`, container drops ALL capabilities and sets
  `allowPrivilegeEscalation: false`. Note there is no
  `runAsNonRoot: true` at pod level — the image's uid 999 is
  non-root in practice, and the explicit `runAsUser: 999` is what
  enforces it.

### NATS JetStream — StatefulSet `nats` (`nats.yaml`)

- Image `nats:2.11-alpine`, 1 replica, `serviceName: nats`.
- Started with `-js -sd /data -m 8222`: JetStream enabled, storage
  under `/data`, monitoring on 8222.
- JetStream data on a PVC (`nats-data`, 1 Gi, `ReadWriteOnce`), so
  streams and durable-consumer positions survive pod restarts.
- Resources: requests 100m / 128 Mi, limits 250m / 256 Mi.
- Probes: HTTP `GET /healthz` on port 8222 for both readiness
  (delay 5s, period 5s) and liveness (delay 15s, period 10s).
- Security context: `seccompProfile: RuntimeDefault` plus dropped
  ALL capabilities and no privilege escalation — **but the NATS
  image runs as root by default and `runAsNonRoot` is intentionally
  not set** (unverified against the image). This is a known gap, not
  an oversight: see `docs/security.md`. Revisit if the image gains a
  non-root user.

### Django API — Deployment `django` (`django.yaml`)

- Image `computeforge/api-gateway:latest`, `imagePullPolicy:
  IfNotPresent`, 1 replica, served by gunicorn (2 workers,
  `--timeout 60`) on port 8000.
- An **init container** (`migrate`) runs `python manage.py migrate
  --noinput` from the same image before the API starts, so the
  deployment only becomes ready once the schema is current.
- Configuration from the `django-config` ConfigMap plus the
  `django-secrets` Secret via `envFrom` (see below).
- Resources: requests 250m / 256 Mi, limits 500m / 512 Mi.
- Probes: HTTP `GET /health` on 8000 — readiness delay 10s /
  period 5s, liveness delay 20s / period 10s. `/health` checks
  database and NATS connectivity.

### Django lifecycle consumer — Deployment `django-consumer` (`django-consumer.yaml`)

- Same image as the API, 1 replica, command `python manage.py
  consume_events`. It applies orchestrator lifecycle/result events
  from NATS JetStream to the authoritative job records in
  PostgreSQL. **Without this Deployment, jobs in a cluster never
  leave QUEUED/SCHEDULING**: the orchestrator publishes events, but
  nothing applies them. The local Compose stack has the equivalent
  `django-consumer` service.
- Resources: requests 100m / 128 Mi, limits 250m / 256 Mi.
- **No HTTP probes — by design.** The consumer has no HTTP server
  at all; there is nothing to probe. It exits non-zero on an
  unrecoverable startup error and Kubernetes restarts it. The
  consumer reconnects to NATS with backoff and resumes from its
  durable consumer position, so a restart replays nothing already
  applied (`ProcessedEvent` dedup in Django).
- Security context: `runAsNonRoot: true`, `seccompProfile:
  RuntimeDefault`, dropped ALL capabilities, no privilege escalation.

### Rust orchestrator — Deployment `orchestrator` (`orchestrator.yaml`)

- Image `computeforge/orchestrator:latest`, `imagePullPolicy:
  IfNotPresent`, 1 replica. Runs with the dedicated
  `orchestrator` ServiceAccount (see RBAC below).
- Environment is set inline in the manifest: `NATS_URL=
  nats://nats:4222`, `WORKER_NAMESPACE=computeforge-workers`,
  `WORKER_IMAGE=computeforge/worker:latest`, admission budgets
  (`MAX_CONCURRENT_JOBS=4`, `MAX_ACTIVE_PODS=16`,
  `MAX_CPU_MILLICORES=8000`, `MAX_MEMORY_MIB=8192`),
  `HEALTH_PORT=8081`, `RUST_LOG=computeforge_orchestrator=info`.
- Resources: requests 100m / 128 Mi, limits 250m / 256 Mi.
- Probes: HTTP `GET /health` on port 8081 (hand-rolled endpoint,
  no HTTP framework) — readiness delay 5s / period 5s, liveness
  delay 10s / period 10s. The endpoint reports NATS state,
  Kubernetes availability, active/tracked jobs, and admission
  counters.
- Security context: `runAsNonRoot: true`, `seccompProfile:
  RuntimeDefault`, dropped ALL capabilities, no privilege escalation.

### Telemetry service — Deployment `telemetry` (`telemetry.yaml`)

- Image `computeforge/telemetry:latest`, `imagePullPolicy:
  IfNotPresent`, **1 replica**. One replica is a design limit, not
  an oversight: SignalR connections are held in memory, so scaling
  past one replica needs a backplane (Redis) or sticky sessions,
  neither of which is wired for the MVP.
- Configuration from the `telemetry-config` ConfigMap plus the
  `telemetry-secrets` Secret via `envFrom`. The service user
  (`Telemetry__ServiceUserEmail` / `Telemetry__ServiceUserPassword`)
  must exist in Django — it is used only to read authoritative job
  records for restart recovery. `JWT_SECRET_KEY` must be the same
  value Django signs with. **The double underscores are required**:
  ASP.NET Core binds `Telemetry:ServiceUserEmail` from the env var
  `Telemetry__ServiceUserEmail`; the old single-underscore names
  never bound, so startup seeding from Django silently never ran
  (see `docs/troubleshooting.md`).
- Resources: requests 250m / 128 Mi, limits 500m / 256 Mi.
- Probes: HTTP `GET /health` on port 5000 — readiness delay 5s /
  period 5s, liveness delay 10s / period 10s.
- Security context: `runAsNonRoot: true`, `seccompProfile:
  RuntimeDefault`, dropped ALL capabilities, no privilege escalation.
- The service needs no RBAC: it talks to NATS, Django, and the
  orchestrator over HTTP/NATS only.

### Frontend — Deployment `frontend` (`frontend.yaml`)

- Image `computeforge/frontend:latest`, `imagePullPolicy:
  IfNotPresent`, 1 replica, Next.js standalone server on port 3000.
- `NEXT_PUBLIC_API_URL` is `http://localhost:8000` in the manifest:
  the browser calls the Django API directly, so the frontend pod
  needs no API proxy. Reach the API from the browser via
  port-forward (see deployment procedure).
- Resources: requests 100m / 128 Mi, limits 250m / 256 Mi.
- Probes: HTTP `GET /` on 3000 — readiness delay 10s / period 5s,
  liveness delay 20s / period 10s.
- Security context: `runAsNonRoot: true`, `seccompProfile:
  RuntimeDefault`, dropped ALL capabilities, no privilege escalation.

## Services — all internal

Every Service is ClusterIP. **Nothing exposes PostgreSQL or NATS
publicly** — there is no LoadBalancer, NodePort, or Ingress anywhere
in the manifests. The telemetry Service has no explicit `type`,
which defaults to ClusterIP.

| Service | Namespace | Port(s) | Backs |
| --- | --- | --- | --- |
| `postgres` | computeforge-system | 5432 | PostgreSQL StatefulSet |
| `nats` | computeforge-system | 4222 (client), 8222 (monitor) | NATS StatefulSet |
| `django` | computeforge-system | 8000 | Django Deployment |
| `telemetry` | computeforge-system | 5000 | Telemetry Deployment |
| `frontend` | computeforge-system | 3000 | Frontend Deployment |

In-cluster DNS names: `postgres.computeforge-system.svc.cluster.local`,
`nats.computeforge-system.svc.cluster.local`, and so on; services
refer to each other by short name (`postgres`, `nats`, `django`,
`orchestrator`) because they share the `computeforge-system`
namespace. From a laptop, reach the API and UI with port-forwards
(see deployment procedure).

## ConfigMaps and Secrets

| Object | Namespace | Contents |
| --- | --- | --- |
| ConfigMap `django-config` | computeforge-system | `DJANGO_DEBUG=false`, `DJANGO_ALLOWED_HOSTS`, `DATABASE_URL`, `NATS_URL`, stream names, `WORKER_NAMESPACE`, `SYSTEM_NAMESPACE`, `WORKER_IMAGE` |
| Secret `django-secrets` | computeforge-system | `DJANGO_SECRET_KEY`, `JWT_SECRET_KEY` |
| ConfigMap `telemetry-config` | computeforge-system | `Nats__Url`, `Nats__Stream`/`Nats__Consumer`, `Django__BaseUrl`, `Orchestrator__BaseUrl`, `Telemetry__ProlongedPendingSeconds`, `Frontend__Origins__0/1` |
| Secret `telemetry-secrets` | computeforge-system | `JWT_SECRET_KEY`, `Telemetry__ServiceUserEmail`, `Telemetry__ServiceUserPassword` |
| Secret `postgres-credentials` | computeforge-system | `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB` |

All three Secrets contain **dev-only placeholders** (e.g.
`change-me-to-a-long-random-string`, `computeforge-dev-password`).
Replace them before any shared deployment — via `kubectl create
secret` or sealed secrets, not by committing real values. Note that
`DATABASE_URL` in `django-config` embeds the dev Postgres password
in a ConfigMap (not a Secret); that is acceptable only because the
value is a dev placeholder, and it should move to a Secret before
any real credential is used.

## Persistent volumes

| PVC (via `volumeClaimTemplates`) | Size | Access | Data |
| --- | --- | --- | --- |
| `postgres-data` (PostgreSQL StatefulSet) | 1 Gi | ReadWriteOnce | PostgreSQL data directory |
| `nats-data` (NATS StatefulSet) | 1 Gi | ReadWriteOnce | JetStream store (`/data`) |

Both use the cluster's default storage class (k3d/kind provide
one). Single-replica StatefulSets, so `ReadWriteOnce` is sufficient.
Deleting a StatefulSet does not delete its PVCs — delete them
explicitly if a clean slate is intended (see `scripts/cleanup.sh`).

## ServiceAccounts, Roles, RoleBindings

There is exactly one ServiceAccount and one RBAC grant in the
whole deployment — the orchestrator's, in `orchestrator.yaml`:

- **ServiceAccount `orchestrator`** in `computeforge-system`
  (the namespace the orchestrator Deployment runs in).
- **Role `orchestrator-workers`** in `computeforge-workers`:
  - `batch` / `jobs`: `create`, `get`, `list`, `watch`, `delete`
  - `""` / `pods`: `get`, `list`, `watch`
  - `""` / `pods/log`: `get`
- **RoleBinding `orchestrator-workers`** in `computeforge-workers`,
  binding the `orchestrator` ServiceAccount (from
  `computeforge-system`) to that Role.

This is least-privilege by construction: the orchestrator can
create/read/watch/delete Jobs and read pods/logs **only in the
worker namespace**. It has no permissions in `computeforge-system`,
no cluster-wide permissions, and no cluster-admin. No other
workload has a ServiceAccount or any RBAC grant — Django, the
consumer, telemetry, and the frontend never touch the Kubernetes
API.

Note: a stale comment at the top of `orchestrator.yaml` mentions
reading Jobs "cluster-wide for status lookups it does not yet
need". There is no ClusterRole or ClusterRoleBinding in the
manifests — the grant is namespace-scoped as described above, and
the comment should be corrected rather than trusted.

## Resource requests and limits

Every container sets both requests and limits (summary; see the
manifests for the exact values):

| Workload | Requests (CPU / memory) | Limits (CPU / memory) |
| --- | --- | --- |
| postgres | 250m / 256 Mi | 500m / 512 Mi |
| nats | 100m / 128 Mi | 250m / 256 Mi |
| django | 250m / 256 Mi | 500m / 512 Mi |
| django-consumer | 100m / 128 Mi | 250m / 256 Mi |
| orchestrator | 100m / 128 Mi | 250m / 256 Mi |
| telemetry | 250m / 128 Mi | 500m / 256 Mi |
| frontend | 100m / 128 Mi | 250m / 256 Mi |

Worker Jobs get their resources from the job submission, not from
these tables: the orchestrator copies the submitted
`cpuRequestMillicores` / `cpuLimitMillicores` /
`memoryRequestMiB` / `memoryLimitMiB` into each Job spec. The
reference Job manifests (`infrastructure/kubernetes/jobs/`) use
250m/1000m for a 1-thread worker and 500m/2000m for a 4-thread
worker — CPU limits must scale with the thread count, or a
4-thread worker is throttled to one core.

## Security contexts (summary)

- Every Deployment pod sets `runAsNonRoot: true` and
  `seccompProfile: RuntimeDefault`; every container sets
  `allowPrivilegeEscalation: false` and drops ALL capabilities.
  Worker Job pods add `readOnlyRootFilesystem: true`.
- PostgreSQL runs as uid/gid 999 with `fsGroup: 999` and seccomp
  RuntimeDefault (no `runAsNonRoot` flag; the explicit uid is the
  enforcement).
- NATS has seccomp RuntimeDefault and dropped capabilities only,
  and **runs as root by default** — the known gap noted above.
- Full audit: `docs/security.md`.

## Worker Jobs

The orchestrator builds one Kubernetes Job per logical task at
runtime (`orchestrator/src/k8s.rs`, pure builder function —
`build_job_spec`). Reference manifests for manual verification live
in `infrastructure/kubernetes/jobs/` (sequential and
multithreaded examples); they are rendered by Kustomize but are
not part of the deployed stack.

- **Deterministic names:** `cf-<first-8-hex-of-job-uuid>-t<partition>`,
  e.g. `cf-99999999-t0`. Labels `computeforge.io/job-id` /
  `computeforge.io/task-id`, plus a `computeforge.io/task-spec`
  annotation carrying the full task spec, so a restart can rebuild
  the request from the cluster alone. Job creation is idempotent:
  an existing Job with the same name is reused, never duplicated.
- **Fixed worker image:** `computeforge/worker:latest`, pulled
  `IfNotPresent`. The container runs the worker binary with fixed
  CLI flags only (`--job-id`, `--task-id`, `--samples`, `--seed`,
  `--partition-index`, `--threads`, `--mode`). No user input ever
  becomes a command, an image, or a manifest field.
- `restartPolicy: Never`, `backoffLimit` = the job's `maxRetries`,
  `activeDeadlineSeconds` = the job's `timeoutSeconds`.
- **Cleanup:** `ttlSecondsAfterFinished: 3600`. Finished worker
  Jobs are garbage-collected by the cluster one hour after they
  finish. That is safe because the monitor polls every 2s and reads
  the RESULT from pod logs within seconds of success — a finished
  Job cannot be deleted before its result is read. Without the TTL,
  completed Jobs would accumulate in the worker namespace forever.
  The TTL is set in the builder (`k8s.rs`) and in both reference
  manifests, and pinned by a unit test
  (`assert_eq!(spec.ttl_seconds_after_finished, Some(3600))`).

## Kustomize render result

`kubectl kustomize infrastructure/kubernetes` renders **22
resources** (verified in this VM with kubectl 1.33.2):

| Kind | Count |
| --- | --- |
| ConfigMap | 2 |
| Deployment | 5 |
| Namespace | 2 |
| Role | 1 |
| RoleBinding | 1 |
| Secret | 3 |
| Service | 5 |
| ServiceAccount | 1 |
| StatefulSet | 2 |
| **Total** | **22** |

The reference worker Jobs under `infrastructure/kubernetes/jobs/`
are not part of the kustomization and are not counted here.

## Deployment procedure

Run on the Mac (needs Docker, k3d, kubectl). Not runnable in the
Linux dev VM.

```bash
./scripts/create-cluster.sh   # k3d cluster "computeforge", 1 agent, Traefik disabled
./scripts/build-images.sh     # docker build: api-gateway, orchestrator, worker, telemetry, frontend
./scripts/load-images.sh      # k3d image import <image> -c computeforge (all five)
./scripts/deploy.sh           # kubectl apply -k infrastructure/kubernetes + rollout waits
./scripts/status.sh           # cluster + local-service health overview
```

What each step does:

1. **create-cluster.sh** — `k3d cluster create computeforge
   --api-port 6443 --agents 1 --k3s-arg
   "--disable=traefik@server:0" --wait`. Conservative budget for
   an 8 GB Mac: one server node plus one agent. Skips creation if
   the cluster already exists.
2. **build-images.sh** — builds the five images tagged
   `computeforge/<name>:latest` for the local architecture (ARM64
   on the Mac; no x86 emulation). A local `docker build` alone does
   not make an image visible inside the cluster, which is why the
   next step exists.
3. **load-images.sh** — `k3d image import` for each of the five
   images into cluster `computeforge` (override with
   `CLUSTER_NAME`).
4. **deploy.sh** — `kubectl apply -k infrastructure/kubernetes`,
   then waits for rollouts with timeouts: StatefulSets postgres
   and nats (120s each), Deployments django (180s),
   django-consumer (120s), orchestrator (120s), telemetry (120s),
   frontend (180s). The Django init container runs migrations
   before the API starts. Prints the port-forward commands for
   the API and UI.
5. **status.sh** — `kubectl get deployments,statefulsets,services,pods`
   in `computeforge-system`, `kubectl get jobs,pods` in
   `computeforge-workers`, plus localhost health checks for the
   local dev stack. A missing cluster is reported, not an error.

After deploy:

```bash
kubectl -n computeforge-system port-forward svc/django 8000:8000
kubectl -n computeforge-system port-forward svc/frontend 3000:3000
```

Then open `http://localhost:3000`, register, and submit a job.
The telemetry service is reachable in-cluster at
`http://telemetry:5000`; port-forward `svc/telemetry 5000:5000`
if direct access is needed.

Before the first deploy, create the telemetry service user in
Django (used only to read authoritative job records for restart
recovery), e.g. via the Django admin or `manage.py shell`, with
the email/password in the `telemetry-secrets` Secret, and set
`JWT_SECRET_KEY` in both `django-secrets` and
`telemetry-secrets` to the same value. The manifests ship
dev-only placeholders — the deployment works with them locally,
but they must be replaced before any shared deployment.

## Verifying a deployment

```bash
kubectl get deployments -n computeforge-system
kubectl get pods -n computeforge-system
kubectl get jobs -n computeforge-workers
kubectl get pods -n computeforge-workers
```

Submit a Monte Carlo job from the dashboard and watch the worker
Jobs appear in `computeforge-workers`, then disappear about an
hour after finishing (the TTL). Check the orchestrator health at
`http://localhost:8081/health` (port-forward the orchestrator
Deployment or exec into the pod — it has no Service; it is only
reached by the telemetry service in-cluster).

## Known limitations

- **No live cluster verification.** Cluster creation, image
  loading, rollout waits, pod startup, probe behaviour, and live
  Job execution are all UNVERIFIED / Mac-side. Manifests are
  YAML-validated and kustomize-rendered only.
- The Docker image builds have never run (no Docker in this VM);
  the C++ worker Dockerfile runs `ctest` in its build stage, but
  the image itself is unverified until the Mac.
- The telemetry Service has no explicit `type` (defaults to
  ClusterIP) — fine, but inconsistent with the other four Services,
  which set it explicitly.
- NATS runs as root (see above).
- `DATABASE_URL` in `django-config` embeds a dev password in a
  ConfigMap rather than a Secret.
- The stale "cluster-wide" comment in `orchestrator.yaml` (see RBAC).
- No Ingress: the frontend and API are reached by port-forward.
  That is deliberate for a local single-node cluster; an Ingress
  would be a later addition, not a missing piece of the MVP.
