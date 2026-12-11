# ComputeForge — Delivery Report

Final delivery report for the complete five-milestone build: a
polyglot Kubernetes-native distributed computing and real-time
observability platform. This report states what is complete, what is
partial, and what is unimplemented, with the actual measured results.
Nothing here is claimed from an unexecuted test.

## What was built

| Milestone | Scope | Status |
| --- | --- | --- |
| Foundation | Django + DRF control plane, JWT auth, NATS JetStream, Rust/C++/C# scaffolds, Next.js design-system frontend, K8s manifests, Compose, cluster scripts | Complete, verified |
| Computation engine | C++20 Monte Carlo worker (splitmix64, OpenMP, structured NDJSON output), CMake/CTest, example K8s Jobs, benchmark harness | Complete, verified |
| Orchestration | Rust orchestrator (Tokio + kube-rs + async-nats), partitioning, Job-spec builder, monitor, aggregation, Django lifecycle consumer with dedup | Complete, verified (live K8s execution unverified — no cluster) |
| Telemetry | C#/.NET 10 telemetry service (durable NATS consumer, SignalR hub, alert engine), live dashboard pages | Complete, verified |
| Final integration | Functionality audit + fixes, 26-step E2E, failure tests, benchmarks, K8s completion, security audit, CI, scripts, full docs | Complete, verified where the VM allows |

## Architecture decisions

- **Django is authoritative** for jobs, tasks, results, and events.
  The orchestrator is the only component that writes to Kubernetes.
  Telemetry projections are derived, never authoritative.
- **NATS JetStream is the event backbone** (streams `COMPUTE_JOBS`,
  `COMPUTE_EVENTS`). Delivery is at-least-once; every consumer
  deduplicates by event id and acks only after durable acceptance.
  Exactly-once execution is not claimed.
- **Aggregation sums raw hits/samples** across partitions, never
  averages estimates. The first valid RESULT per task wins;
  duplicates are excluded.
- **Partitioning is exact**: remainder to the earliest partitions,
  seeds `base + index`, deterministic Job names
  (`cf-<uuid8>-t<partition>`).
- **One retry rule**: the Kubernetes Job's `backoffLimit`. The
  orchestrator never creates a second Job for a failed task.
- **Ownership everywhere**: cross-user access answers 404, never 403.
  Tokens travel only in the `Authorization: Bearer` header, never in
  URLs (SignalR uses the LongPolling transport for this reason).
- **No simulated execution, no fake metrics**: every state the UI
  shows comes from a real backend run; unfinished controls are
  visibly disabled with an explanation (Mandelbrot).

## Actual build and test results

Final re-run, 2026-12-08, in this VM (Linux x86_64, shared
~1.5-CPU cell):

| Suite | Result |
| --- | --- |
| Django pytest (`api-gateway`) | **36 passed** |
| Rust cargo test (`orchestrator`) | **35 passed** |
| C++ ctest (`compute-engine`) | **2/2 passed** |
| .NET build (`telemetry-service`, Release) | **0 errors, 0 warnings** |
| .NET `dotnet test` | **UNVERIFIED** — testhost never connects back to vstest.console in this VM (90 s timeout, tried repeatedly, Test SDK 17.12.0 → 17.14.1). The 5 xUnit tests compile. Run on the Mac. A temporary console harness passed 13/13 — that is a harness, not a substitute. |
| Frontend lint (`eslint .`) | **0 errors, 0 warnings** |
| Frontend `tsc --noEmit` | **exit 0** |
| Frontend `next build` | **passes** (12 routes) |
| Real-browser render (Playwright, Chromium) | **24/25 checks** — login, overview (cluster health, honest "Kubernetes: unavailable"), submit → job detail with live SignalR updates ending in the honest FAILED state, workers, benchmarks, alerts pages, cross-user job detail shows the error panel, 0 console errors, no `access_token` in any request URL. The one miss: the overview "Recent alerts" strip — a timing artifact (alerts for the test user had been lost in telemetry restarts and no new failure event had arrived yet at overview time; the alerts page itself showed the JobFailed alert). |
| API end-to-end (`tests/e2e/api_e2e.py`, 22 checks) | **22/22 passed** against the live stack, and the earlier scratch run recorded 18/19 (the one miss was the script's own expectation, not a product bug — cancel on an already-FAILED job correctly returns 409). |

## End-to-end verification (26 steps)

Full per-step table: `tests/e2e/README.md`. Summary:

- **Verified live**: steps 2–4, 7–14, 17–22, 24 (cancel via the
  orchestrator-down path), 26 — registration, login, job submission,
  exact partitioning (4 tasks, 1,000,000 samples, seeds 42–45),
  orchestrator verdict, lifecycle events in Postgres, result 404 for
  failed jobs, telemetry REST endpoints, cross-user 404s,
  unauthenticated 401, oversize-samples 400.
- **UNVERIFIED / Mac-side** (need a live cluster, not faked): steps 1,
  5, 6, 15, 16, 25 — cluster start, worker image load, K8s Job
  creation, C++ worker execution in a pod, worker termination on
  cancel. Step 24's live-worker-termination part is likewise
  unverified.

## Controlled failure tests

| Test | Observed outcome |
| --- | --- |
| Worker error exit | PASS — invalid args exit 2 with descriptive stderr; valid 1M run prints CONFIG + 8 PROGRESS + RESULT (Pi 3.140748, error 0.000845), exit 0 |
| Orchestrator restart | PASS — job submitted while orchestrator down stayed QUEUED; cancel 200 → CANCELLED; no resurrection after restart; new job consumed → FAILED `kubernetes_unavailable` |
| Telemetry restart | PASS after fix — seeding bug found and fixed (see below); "Seeded 1 jobs from Django", `trackedJobs` restores to 1, summary returns real data |
| SignalR disconnect | Covered by the real-browser render (24/25, 0 console errors); the frontend reconnects and re-fetches |
| Duplicate job request | PASS — duplicate JOB_SUBMITTED republished with a fresh NATS Msg-Id left Django events unchanged (4 → 4) |
| Duplicate task result | Covered by cargo aggregation tests (duplicate attempts excluded) |
| Pod termination / job timeout (live) | UNVERIFIED — no cluster |

## Audit fixes (final integration)

Real defects found and fixed during the final audit:

1. **Telemetry Django seeding never ran.** Two stacked causes:
   (a) the service-user env vars used single underscores
   (`TELEMETRY_SERVICE_USER_EMAIL`), which never bind in ASP.NET
   Core — renamed to `Telemetry__ServiceUserEmail` /
   `Telemetry__ServiceUserPassword` in `telemetry.yaml`,
   `docker-compose.yml`, `.env.example`. (b) Even with correct
   names, login got HTTP 400 (exactly 207 bytes, the
   both-fields-required body) because .NET `PostAsJsonAsync` sends
   `Transfer-Encoding: chunked`, which Django's dev server (wsgiref)
   does not decode. `DjangoClient.LoginAsync` now sends
   `StringContent` (sets `Content-Length`). Verified end-to-end
   after the fix.
2. **No `django-consumer` Deployment in Kubernetes** — created it;
   without the lifecycle consumer, orchestrator events never reach
   Django and jobs never complete in a cluster.
3. **No orchestrator service in Compose** — added it; telemetry's
   `http://orchestrator:8081` would otherwise not resolve.
4. **`deploy.sh` missing the telemetry image** — split into
   `build-images.sh` (all 5 images), `load-images.sh` (k3d import),
   `deploy.sh` (apply-only + rollout waits).
5. **Completed K8s Jobs never cleaned up** — added
   `ttl_seconds_after_finished: 3600` to the Rust Job-spec builder
   (+ test assert) and both example Job manifests.
6. **No security contexts on Deployments/StatefulSets** — added
   `runAsNonRoot` + `seccompProfile: RuntimeDefault` + drop ALL caps
   (postgres `999:999` + `fsGroup 999`; nats seccomp only).
7. **No ESLint config** — created `frontend/eslint.config.mjs` and
   fixed the 3 warnings it found.
8. **Stale frontend build served 400s on chunks** — the running
   `next start` predated a rebuild; restart the frontend server
   after any rebuild.

## Benchmarks (measured)

Method and full tables: `docs/benchmarking.md`. Hardware: this VM,
Linux x86_64, shared ~1.5-CPU cell, g++ 13.3.0, C++20, OpenMP.
Medians from repeated trials (36 RESULT records in
`benchmarks/monte-carlo-local-results.ndjson`):

| Samples | Sequential | 4-thread | Speedup |
| --- | --- | --- | --- |
| 1M | 1.0 ms | 7.0 ms | 0.14x |
| 10M | 8.0 ms | 7.0 ms | 1.14x |
| 50M | 37.0 ms | 16.0 ms | 2.31x |
| 1B | 785 ms | 608 ms | 1.29x |

Pi error shrinks with samples (0.0025 at 1M, 0.000014 at 1B).
Multithreaded trials are noisy on this shared cell (1M 4T: 3–29 ms;
50M 4T: 10–70 ms; 1B 4T: 591–704 ms). The 50M 2.31x median exceeds
the ~1.5x CPU ceiling and is flagged as untrustworthy (likely a
scheduling artifact); the honest headline is ~1.2–1.3x at 1B.
**The distributed leg was not run — no cluster — and no distributed
numbers are claimed.** The honest expectation (from the estimate
anchor) is that orchestration overhead (pod startup ~1–3 s)
dominates at small sizes. Re-measure on the Mac.

Research question: does the platform deliver genuine distributed
parallel computation with honest observability? The single-node
Kubernetes design demonstrates containerized parallel execution; it
does **not** verify multi-machine scalability, and no such claim is
made. Single-node tests prove the orchestration, partitioning,
aggregation, and observability machinery — not scale-out.

## Kubernetes status

- Manifests complete: namespaces (`computeforge`,
  `computeforge-workers`), 5 Deployments, 2 StatefulSets, 5
  Services (all ClusterIP-internal — Postgres and NATS are never
  exposed publicly), ConfigMaps, Secrets, PVCs, ServiceAccounts,
  least-privilege Role/RoleBinding (orchestrator scoped to the worker
  namespace only), requests/limits, probes, security contexts, Job
  TTL cleanup. Kustomize renders 22 resources cleanly; all YAML
  parses.
- **Live status: UNVERIFIED.** No cluster exists in this VM (Docker
  is blocked), so cluster creation, image builds/loads, `deploy.sh`,
  live Job execution, pod watching, real retries, and live
  aggregation have never run. They are Mac-side. Jobs submitted
  here fail fast with the real reason `kubernetes_unavailable` —
  that path is verified live, including the exact failure reason in
  the job record and the orchestrator health endpoint.

## Security verification

Full audit: `docs/security.md`. Verified live or by inspection:

- Password hashing: Django default (PBKDF2).
- JWT: telemetry validates with the same HMAC secret Django signs
  with; access lifetime 60 min; tokens in the `Authorization: Bearer`
  header only.
- Ownership: cross-user GET/cancel/result/telemetry all return 404;
  unauthenticated GET returns 401 (verified live in the E2E).
- Cancellation is authorized and terminal-state-safe (cancel on a
  terminal job returns 409).
- SignalR subscriptions are ownership-checked (401 for unauthorized).
- Parameters validated server-side (algorithm allowlist, samples
  cap, workers 1–16, timeout 10–3600 s, maxRetries 0–5, CPU/memory
  requests+limits required).
- No arbitrary commands, images, or manifests from users; the worker
  CLI takes fixed args and the orchestrator builds Job specs from a
  pure builder with a fixed worker image.
- No hardcoded secrets in source (grep-verified; only test passwords
  and dev-only placeholders in `.env.example`).
- **Limitation: NATS has no authentication configured** (local dev,
  localhost/ClusterIP-internal only). Add user/password + TLS before
  any shared deployment.

## Partial and unimplemented features

| Item | Status |
| --- | --- |
| Live K8s Job execution / pod watching / real retries / live aggregation | Unimplemented in this VM — needs a cluster; Mac-side |
| `docker compose up` full-stack run | Never ran here (no Docker); manifests + Compose authored |
| C++ worker Docker image build | Never built (no Docker); Dockerfile authored, runs `ctest` in its build stage |
| .NET `dotnet test` | Never completed here (testhost); Mac-side |
| Mandelbrot workload | Not implemented (secondary, deferred); Django validation rejects `MANDELBROT` submissions with a 400 (`is not available yet`), and the orchestrator rejects any algorithm other than `MONTE_CARLO_PI` |
| `job_attempts` / `benchmark_runs` tables | Defined (models + serializers) but with no verified writer in the current code; not populated — see `docs/database-design.md` |
| Prometheus / Grafana | Not implemented (optional, hardware-constrained) |
| Helm chart | Not implemented (core deployment is Kustomize) |
| Durable orchestrator queue | Not implemented — in-memory FIFO queue is lost on orchestrator crash; admitted jobs survive via cluster reconciliation |
| Telemetry alert/projection persistence | Partial — seeding restores only service-user-owned jobs; other users' alerts/projections are lost on telemetry restart and return as new live events flow |
| SignalR scale-out | Not implemented — 1 replica, in-memory connections; a backplane is needed past one replica |
| CI workflow | Authored (`.github/workflows/ci.yml`) but cannot be pushed by the GitHub connector — add it by hand on GitHub |

## Hardware constraints (this VM)

Linux x86_64, 8 GB RAM, shared ~1.5-CPU cell. Docker is blocked
(`setns: operation not permitted`), so no containers and no local
Kubernetes cluster. Services run as nohup processes and do not
survive a restart. PostgreSQL data under ephemeral `/var` was lost
on a VM restart (~05:40 EST 2026-12-08) and had to be recreated
from scratch; NATS data under `~/nats-data` survived. qwen2.5:7b
does not fit this VM's RAM (irrelevant to this project, noted for
the record). Multithreaded speedups measured here are capped by the
shared cell and are not representative of the Mac.

## Startup and demo instructions

### Start the stack on the Mac (cluster path)

```bash
cp .env.example .env        # fill in real values; never commit .env
./scripts/bootstrap.sh      # prerequisite checks
./scripts/create-cluster.sh # k3d single-node cluster
./scripts/build-images.sh   # build all 5 service images
./scripts/load-images.sh    # import images into the cluster
./scripts/deploy.sh         # apply manifests, wait for rollouts
./scripts/status.sh         # health check
kubectl -n computeforge port-forward svc/django 8000:8000
kubectl -n computeforge port-forward svc/frontend 3000:3000
```

Then open http://127.0.0.1:3000, register, and submit a job from
the dashboard. `./scripts/cleanup.sh` tears down (asks for explicit
confirmation first).

### Start the stack without a cluster (local dev)

```bash
docker compose -f infrastructure/docker-compose.yml up --build
```

Jobs submitted this way fail honestly with
`kubernetes_unavailable` — there is no cluster for the orchestrator
to use. Everything else (auth, submission, partitioning, events,
telemetry, dashboard) works.

### The 6 demos

1. **Distributed computation** — submit a DISTRIBUTED Monte Carlo
   job (1M samples, 4 workers) from the dashboard; watch the 4 task
   cards, live sample-count progress, event timeline, and the
   aggregated Pi result. **Mac-side** (needs a cluster); without one
   the job fails honestly with `kubernetes_unavailable`.
2. **Parallel performance** — run `./scripts/benchmark.sh` (or the
   worker directly: `./compute-engine/build/compute-worker
   --samples 1000000000 --threads 1` vs `--threads 4`); compare the
   medians in `docs/benchmarking.md`. Reproducible in this VM.
3. **Failure recovery** — stop the orchestrator, submit a job (it
   stays QUEUED), restart the orchestrator, watch it get consumed;
   restart the telemetry service and watch `trackedJobs` restore
   via Django seeding. Reproducible in this VM (see
   `tests/e2e/README.md` for the exact procedures).
4. **Cancellation** — submit a job, cancel it from the dashboard or
   `POST /api/v1/jobs/<id>/cancel`; the job goes CANCELLED and stays
   cancelled across an orchestrator restart. Reproducible in this VM
   via the orchestrator-down path; live worker termination on cancel
   is **Mac-side**.
5. **Persistence** — submit jobs, restart Django/Postgres (recreate
   the DB from migrations after a VM restart), and confirm jobs,
   tasks, events, and results survive in PostgreSQL; restart the
   telemetry service and confirm seeding restores its projections.
   Reproducible in this VM (with the VM-restart DB caveat above).
6. **Kubernetes infrastructure commands** — `kubectl get pods -n
   computeforge`, `kubectl get jobs -n computeforge-workers`,
   `kubectl logs`, `kubectl describe`, `./scripts/status.sh`.
   **Mac-side** (needs a cluster).

### API quick check (no cluster needed)

```bash
# register + login, then submit (see README.md for the full payloads)
curl -s -X POST http://127.0.0.1:8000/api/v1/auth/login \
  -H 'Content-Type: application/json' \
  -d '{"email":"demo@computeforge.local","password":"demo-password-123"}'
python3 tests/e2e/api_e2e.py   # 22 checks against the live stack
```

## Documentation map

- `README.md` — overview, quick start, example requests, results
- `docs/architecture.md` — system design and diagrams
- `docs/api-design.md` — REST API reference
- `docs/event-contracts.md` — NATS subjects, payloads, dedup rules
- `docs/database-design.md` — PostgreSQL schema and patterns
- `docs/compute-engine.md` — C++ worker internals and benchmarks
- `docs/orchestration.md` — Rust orchestrator internals
- `docs/telemetry.md` — C# telemetry service internals
- `docs/kubernetes.md` — deployment reference
- `docs/security.md` — security audit
- `docs/benchmarking.md` — benchmark method and measured results
- `docs/troubleshooting.md` — real problems found and their fixes
- `tests/e2e/README.md` — 26-step E2E procedure with actual outcomes
- `PROGRESS.md` — milestone-by-milestone verification record

## Future improvements

- Durable orchestrator queue (persist admitted-but-unsubmitted jobs,
  e.g. in Postgres or a JetStream work queue) so queued jobs survive
  an orchestrator crash.
- Telemetry projection/alert persistence (disk snapshot or replay
  from the `COMPUTE_EVENTS` stream) so other users' alerts survive
  a telemetry restart.
- NATS authentication (user/password + TLS) and per-service
  credentials.
- SignalR backplane (Redis) or sticky sessions for multi-replica
  telemetry.
- Mandelbrot workload (the deferred secondary algorithm).
- Prometheus/Grafana metrics and a Helm chart, once the core
  deployment is proven on a live cluster.
- Multi-node cluster verification (real multi-machine scalability)
  and distributed benchmark numbers at 1M/10M/50M/1B.
- `dotnet test` execution on the Mac (blocked only by this VM's
  testhost issue).
