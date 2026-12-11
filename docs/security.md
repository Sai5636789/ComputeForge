# Security audit

Audit of ComputeForge against the security requirements in the
project spec (section: security audit). Each item names the actual
mechanism in the code, where it lives, and its verification status.
Nothing here is claimed on the basis of intent alone — items that
have only been inspected, not exercised, say so.

Verification statuses used below:

- **Verified live** — exercised against the running local stack
  (real Django, NATS, orchestrator, telemetry, browser).
- **Verified by test suite** — covered by an automated test that
  passes (Django pytest 36 passed, Rust `cargo test` 35 passed,
  C++ `ctest` 2/2; .NET `dotnet test` is UNVERIFIED in this VM —
  see below).
- **Code-verified** — inspected in source; not exercised live.
- **Limitation** — a real gap, recorded honestly.

## 1. Secure password hashing

**Mechanism.** Django's default password hasher (PBKDF2). The
project sets no custom `PASSWORD_HASHERS` in
`api-gateway/config/settings.py`, so Django's default applies:
PBKDF2 with a per-password salt and a high iteration count. The
registration serializer derives the `username` from the email and
stores only the hash — plaintext passwords are never persisted and
never logged.

**Verification:** verified by test suite — registration and login
are covered by the Django tests (36 passed), and login was
exercised live in the browser renders. The hasher itself is
Django's stock implementation, not custom code.

## 2. JWT validation

**Mechanism.** Django signs access tokens with
`djangorestframework-simplejwt` (`SIMPLE_JWT` in
`api-gateway/config/settings.py`): access lifetime 60 minutes
(`JWT_ACCESS_TOKEN_LIFETIME_MINUTES`, default 60), refresh
lifetime 1 day. The telemetry service validates those same tokens
with the **same HMAC secret Django signs with**: `Program.cs`
reads `JWT_SECRET_KEY` (or `Jwt:SigningKey`), builds a
`SymmetricSecurityKey`, and validates the issuer signing key,
lifetime (2-minute clock skew), with issuer/audience validation
off — the tokens are first-party, issued by Django for this
platform. **If no signing key is configured, the telemetry service
refuses to start** (`InvalidOperationException`), so there is no
mode in which it runs unauthenticated.

Tokens travel in the `Authorization: Bearer` header only — never
in URLs or query parameters. That constraint is why the SignalR
client uses the **LongPolling transport only**: its XHR/fetch
requests can carry the header, while a WebSocket handshake cannot
and the SSE transport is EventSource-based and also cannot send
headers (the client would have to put the token in the URL). This
was a real bug caught by the browser render check, not a
theoretical concern — see `docs/troubleshooting.md`.

**Verification:** verified live. The browser render check confirmed
no `access_token` appears in any request URL, and cross-user job
access is rejected (below).

## 3. Job ownership

**Mechanism.** Every job, task, result, and event is owner-scoped
in Django: querysets filter on `owner=request.user`
(`api-gateway/apps/jobs/views.py`), so a job belonging to another
user is indistinguishable from a nonexistent one. Cross-user
access answers **404, never 403** — a 403 would confirm the job
exists. The telemetry service enforces the same rule on its side:
`DjangoClient.GetJobWithAccessAsync` treats Django's 404 as "not
accessible" and fails closed with 503 when Django is unreachable
(ownership cannot be verified, so nothing is served). Unauthenticated
requests answer **401**.

**Verification:** verified live and by test suite. The browser
render check loaded another user's job detail page and got the
error panel (no leaked data) and a hub 401; the Django suite has
an owner-scoping test (`test_job_list_and_detail_are_owner_scoped`).

## 4. Authorized job cancellation

**Mechanism.** Cancel is a POST to `/api/v1/jobs/{jobId}/cancel`
on the owner-scoped viewset, so only the owner can cancel. A job
already in a terminal state rejects the cancel with **409
Conflict** (`{error: {code: "conflict", message: "Job is already
<STATUS>."}}` in `views.py`). A non-terminal cancel moves the job
to CANCELLING, publishes `JOB_CANCEL_REQUESTED` to NATS, and the
orchestrator deletes the corresponding worker Jobs by the
`computeforge.io/job-id` label only — no other job's resources are
touched. Completion wins over cancellation once aggregation has
started (recorded in the orchestrator's monitor).

**Verification:** verified by test suite — `test_cancel_queued_job`
asserts the second cancel returns 409. Live end-to-end cancel
(submit a long job, cancel it, verify worker termination) is part
of the final integration checklist and is **UNVERIFIED / Mac-side**:
it needs a live cluster.

## 5. Authorized result access

**Mechanism.** Results are served through the same owner-scoped
viewset (`GET /api/v1/jobs/{jobId}/result`), so the ownership rule
in item 3 covers them: another user's result answers 404. The
telemetry REST endpoints (`/api/v1/telemetry/jobs/{jobId}`,
`/timeline`, `/summary`, `/alerts`) verify ownership with the
caller's own JWT against Django first, and fail closed with 503
when Django is unreachable.

**Verification:** verified live for the telemetry path (cross-user
job detail shows no data) and by test suite for the Django path
(owner-scoped detail). The telemetry result endpoint itself has
not been separately exercised cross-user; it shares the
`GetJobWithAccessAsync` check with the endpoints that were.

## 6. SignalR subscription authorization

**Mechanism.** `TelemetryHub.SubscribeToJob(jobId)` verifies
ownership against Django (`GetJobWithAccessAsync`) before adding
the connection to the job's group. An unauthorized subscription is
rejected with a `HubException` ("Job not found or not
accessible.") — the caller never receives another user's events.
Invalid job ids and unauthenticated callers are rejected the same
way. On success the hub sends the current snapshot immediately, so
the client does not need a second, unauthenticated channel.

**Verification:** verified live — the browser render check
confirmed the hub returns 401 for a cross-user subscription and no
other user's events leak. Unauthenticated (no token at all)
subscription rejection is code-verified (`HubException` for
missing identity) and has not been separately exercised live.

## 7. NATS service authentication — NOT configured (limitation)

**Mechanism: none.** The NATS server runs with JetStream enabled
and no authentication: `infrastructure/kubernetes/nats.yaml`
starts it with `-js -sd /data -m 8222` and no `--user`, `--pass`,
or authorization config, and the Compose service is the same.
Anything that can reach port 4222 can publish and subscribe to
every subject, including job commands and lifecycle events.

**Why this is accepted for the MVP, and its limits.** The exposure
is bounded, not absent: NATS is ClusterIP-internal in Kubernetes
(no LoadBalancer/NodePort/Ingress — see `docs/kubernetes.md`) and
bound to localhost in local development, so it is reachable only
from inside the cluster or the developer's own machine. There is
no public surface. That is a containment argument, not
authentication, and it does not survive a shared or multi-tenant
cluster.

**Future hardening (not implemented):** NATS user/password
authentication (or token auth) for every client, TLS on the client
port, and per-subject authorization so the Django publisher, the
orchestrator, the consumer, and telemetry each hold only the
credentials for the subjects they need. Until then, treat NATS as
a trusted-internal service and do not expose port 4222 beyond the
cluster or localhost.

**Verification:** code-verified — the absence of auth config was
confirmed by reading `nats.yaml` and `docker-compose.yml`. No
credential exists to test.

## 8. Restricted Kubernetes RBAC

**Mechanism.** One ServiceAccount (`orchestrator`, in
`computeforge-system`), one Role (`orchestrator-workers`, in
`computeforge-workers`), one RoleBinding between them. The Role
grants, in the worker namespace only:

- `batch` / `jobs`: `create`, `get`, `list`, `watch`, `delete`
- `""` / `pods`: `get`, `list`, `watch`
- `""` / `pods/log`: `get`

No cluster-wide permissions, no cluster-admin, no permissions in
`computeforge-system`, and no other workload has any RBAC grant at
all. Django, the consumer, telemetry, and the frontend never touch
the Kubernetes API.

**Verification:** code-verified and render-verified — the grant is
confirmed in the kustomize-rendered output (22 resources). It has
never been exercised against a live API server, so the exact
verb/resource coverage against real kube-rs calls is **UNVERIFIED
/ Mac-side**. If a call fails with a 403 in the cluster, widen the
Role only for the verb that failed — do not jump to cluster-admin.

## 9. Validated workload parameters

**Mechanism.** All user input is validated server-side in
`api-gateway/apps/jobs/validation.py`, against limits in
`api-gateway/config/settings.py` that mirror
`shared-contracts/jobs/job-request.schema.json`. The algorithm is
an allowlist lookup (`ALGORITHMS` in `apps/workloads/algorithms.py`):
only `MONTE_CARLO_PI` is available; `MANDELBROT` is listed with
`available: false` and is rejected with an explicit reason. Caps:

| Field | Rule |
| --- | --- |
| `name` | required string, ≤ 128 chars |
| `parameters.samples` | integer, 1 – 1,000,000,000 |
| `parameters.seed` | non-negative integer (booleans rejected) |
| `execution.mode` | `SEQUENTIAL`, `MULTITHREADED`, or `DISTRIBUTED` only |
| `execution.workers` | integer, 1 – 16 |
| `execution.threadsPerWorker` | integer, 1 – 16 |
| `execution.cpuRequestMillicores` / `cpuLimitMillicores` | integer, 10 – 8,000 / 10 – 16,000; limit ≥ request |
| `execution.memoryRequestMiB` / `memoryLimitMiB` | integer, 10 – 8,192 / 10 – 16,384; limit ≥ request |
| `execution.maxRetries` | integer, 0 – 5 |
| `execution.timeoutSeconds` | integer, 10 – 3,600 |

Mode consistency is enforced too: SEQUENTIAL requires workers = 1
and threads = 1; MULTITHREADED requires workers = 1. The
orchestrator re-validates the request against the shared contracts
before provisioning, so a malformed message that somehow reached
NATS is still rejected before any Job is created. The C++ worker
re-validates its own CLI arguments (samples ≤ 1e9, threads ≤ 16,
exit 2 on invalid input).

**Verification:** verified by test suite — Django validation tests
cover the caps and mode rules, and the Rust suite covers request
validation and task-list cross-checks. The frontend also validates,
but only as a convenience; the server is the enforcement point.

## 10. Maximum resource limits and job duration

**Mechanism.** CPU and memory requests **and** limits are required
on submit (missing values are a validation error, not a default),
capped as in item 9, and copied verbatim into each worker Job spec
by the orchestrator (`orchestrator/src/k8s.rs`) — a job cannot ask
for resources the platform will not grant, and it cannot run
without limits. Duration is bounded by `activeDeadlineSeconds` =
the submitted `timeoutSeconds` (10–3,600s) on every worker Job;
the cluster kills the Job at the deadline and the monitor records
the timeout. The orchestrator's admission budgets add a second
ceiling: max 4 concurrent jobs, 16 active pods, 8,000m CPU, 8,192
MiB memory requested across the platform (configurable by env).

**Verification:** verified by test suite (validation caps;
Job-spec builder tests assert the deadline and resource fields).
Live enforcement — a Job actually being killed at its deadline,
and admission actually refusing an over-budget job — needs a
cluster and is **UNVERIFIED / Mac-side**.

## 11. No arbitrary commands, images, or manifests

**Mechanism.** Three independent layers, each sufficient on its own:

- **Worker CLI takes fixed arguments only.** The C++ binary accepts
  `--job-id`, `--task-id`, `--samples`, `--seed`,
  `--partition-index`, `--threads`, `--mode` — nothing else.
  Unknown flags are rejected, and the binary only ever runs the
  Monte Carlo computation. There is no shell, no script execution,
  no `exec` of user input.
- **Algorithm is an enum, validated.** The only executable code
  path is the one the algorithm name selects, and the allowlist in
  item 9 permits exactly one algorithm. A user cannot name a
  different binary, image, or script.
- **The orchestrator builds Job specs from a pure builder with a
  fixed worker image.** `build_job_spec` in `k8s.rs` constructs the
  Job from validated fields only — `computeforge/worker:latest`,
  `IfNotPresent`, fixed args, fixed security context. No user input
  ever becomes a manifest field, an image name, a command, or an
  environment variable in a Job. There is no endpoint that accepts
  a manifest.

**Verification:** code-verified and test-verified — the Job-spec
builder tests assert the fixed image, args, and security context,
and the C++ config tests assert unknown/invalid arguments are
rejected. There is no code path to test beyond these; the claim
rests on the absence of any such input channel, which was checked
by reading the submission, orchestration, and worker code.

## 12. No hardcoded secrets in source

**Mechanism.** Configuration comes from environment variables and
Kubernetes Secrets only. The only literal credential-like strings
in the repository are:

- Dev-only placeholders in `.env.example`, the Kubernetes
  manifests, and `docker-compose.yml`:
  `change-me-to-a-long-random-string`,
  `computeforge-dev-password`, and the `computeforge` Postgres
  user/database names. Every one is labelled dev-only in a comment
  and must be replaced before any shared deployment.
- `ci-only-insecure-test-key` in `.github/workflows/ci.yml`, used
  only by the CI Django tests against an ephemeral Postgres.

No real credential, token, or private key is committed. Secrets
are injected via `envFrom` (ConfigMap + Secret refs) in the
manifests and via environment in Compose; the Django `DATABASE_URL`
in `django-config` embeds the dev Postgres password in a ConfigMap
rather than a Secret — acceptable only because the value is a dev
placeholder, and it should move to a Secret before any real
credential is used.

**Verification:** grep-verified across the application source
(`api-gateway`, `orchestrator`, `telemetry-service`, `frontend`,
excluding vendored dependencies and virtual environments) — the
only password-like literals found are the placeholders listed
above and test fixtures. This is a snapshot check, not a
guarantee: re-run the grep before any push that adds config, and
never commit a real `.env` (it is gitignored).

## Known gaps and residual risks

- **NATS has no authentication** (item 7) — the largest gap.
  Contained by internal-only networking; harden before any shared
  cluster.
- **NATS runs as root** in its container (`runAsNonRoot` not set —
  see `docs/kubernetes.md`). Seccomp and dropped capabilities
  mitigate, but a non-root NATS image would be better.
- **`.NET `dotnet test` never completed in this VM** (testhost
  never connects back to vstest.console; see
  `docs/troubleshooting.md`). The 5 xUnit tests compile, and the
  same assertions plus store scenarios passed 13/13 via a temporary
  console harness — but that harness is not a substitute for
  `dotnet test`. Run it on the Mac. The C# authorization logic
  (items 2, 3, 6) is therefore verified live and by harness, not by
  the xUnit runner.
- **Telemetry JWT validation turns issuer/audience validation
  off.** Correct for first-party tokens from Django, but it means
  a token signed with the same secret for any purpose would
  validate. Keep the secret shared only between Django and
  telemetry, and rotate it if it ever leaks.
- **The Django consumer's unknown-job skip is permanent.** An event
  for a job that does not exist is recorded as processed and acked.
  Correct now that Django publishes only after commit, but a future
  producer bug that publishes early would silently lose events.
- **Queued (unadmitted) jobs are lost if the orchestrator
  crashes.** The FIFO queue is in-memory; a durable queue is
  deferred. This is an availability gap, not a security one, but it
  means a job can disappear without a traceable failure.
- **Secrets in the manifests are placeholders.** The deployment
  works with them locally, which is exactly the risk: nothing
  fails loudly if they are never replaced.
