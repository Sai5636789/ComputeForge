# End-to-end verification — ComputeForge

The reproducible 26-step manual end-to-end workflow from the project
spec, with the **actual outcome recorded for each step**. Steps that
need a live Kubernetes cluster are marked **UNVERIFIED / Mac-side** —
they were not executed, and are not marked passed. Steps run against
the live local stack (Django + PostgreSQL + NATS + Rust orchestrator +
C# telemetry + Next.js, all as local processes in this VM) are marked
with what was actually observed.

Environment for the runs recorded here: this VM (Linux x86_64, no
Docker, therefore no local Kubernetes cluster). Services ran as local
processes, not as Kubernetes Deployments — where a step says "deploy",
the local-process equivalent was what ran, and that is noted per step.

## The 26-step workflow — actual outcomes

| Step | Spec step | Outcome | Evidence |
| --- | --- | --- | --- |
| 1 | Start the local Kubernetes cluster | **UNVERIFIED / Mac-side** — no cluster exists in this VM (Docker cannot run here); cluster creation was never executed | — |
| 2 | Deploy PostgreSQL | Verified live (local process, not a cluster StatefulSet). PostgreSQL 16 running; job rows, tasks, and events persisted and confirmed by direct SQL | PROGRESS.md, foundation verification |
| 3 | Deploy NATS JetStream | Verified live (local process). `COMPUTE_JOBS` and `COMPUTE_EVENTS` streams; `JOB_SUBMITTED` read back by a real NATS client | PROGRESS.md |
| 4 | Deploy Django | Verified live (local process, gunicorn/dev server on :8000). Register/login/job APIs exercised by the API driver and the browser render | `tests/e2e/api_e2e.py`; browser render |
| 5 | Deploy Rust orchestrator | **UNVERIFIED / Mac-side** as a cluster Deployment. The orchestrator binary itself ran live as a local process and consumed real NATS commands (see steps 12–13), but its Kubernetes Deployment was never applied | `orchestrator/target/release/computeforge-orchestrator` |
| 6 | Load the C++ worker image | **UNVERIFIED / Mac-side** — the worker image has never been built (no Docker); `load-images.sh` never ran | — |
| 7 | Deploy ASP.NET Core telemetry | Verified live (local process on :5000). Health, telemetry REST, and SignalR exercised by the API driver and the browser render | `tests/e2e/api_e2e.py`; browser render |
| 8 | Start or deploy Next.js | Verified live (production standalone server on :3000). Full browser render: register → overview → submit → job detail → job list → logout/login, 0 console errors | Browser render (see below) |
| 9 | Register a user | Verified live — `POST /api/v1/auth/register` returns 201 (or 400 if the test user already exists, then login proceeds) | `api_e2e.py` check 1 |
| 10 | Log in | Verified live — JWT obtained via `POST /api/v1/auth/login` | `api_e2e.py` check 2 |
| 11 | Submit a Monte Carlo job | Verified live — DISTRIBUTED job, 1,000,000 samples, seed 42, 4 workers, submitted via the API | `api_e2e.py` check 3 |
| 12 | Verify durable job request publication | Verified live — `JOB_SUBMITTED` read back from the `COMPUTE_JOBS` JetStream stream by a real NATS client, with the exact task list | PROGRESS.md; `api_e2e.py` check 5 (events) |
| 13 | Verify Rust receives the request | Verified live — the orchestrator consumed the request and published `JOB_SCHEDULING` then `JOB_FAILED` (`kubernetes_unavailable`) within seconds | `api_e2e.py` check 5 |
| 14 | Verify workload partitioning | Verified live — 4 tasks, exact total 1,000,000 samples, distinct per-partition seeds (42, 43, 44, 45) | `api_e2e.py` check 4 |
| 15 | Verify Kubernetes Job creation | **UNVERIFIED / Mac-side** — no cluster, so no Job was ever created. The Job-spec builder is unit-tested (cargo test) and the example manifests are kustomize-rendered and structurally checked only | `docs/orchestration.md` |
| 16 | Verify actual C++ worker execution | **UNVERIFIED / Mac-side** — no cluster, so no worker pod ever ran. The worker binary itself is verified locally (see "Worker error exit" in the failure matrix) but not as a Kubernetes Job | — |
| 17 | Verify live SignalR progress | Verified live — the browser render showed live SignalR updates on the job detail page, ending in the honest FAILED state (`kubernetes_unavailable`); no fake timers | Browser render |
| 18 | Verify result aggregation | Verified at the unit level and via the failed-job path (see note below). Successful multi-worker aggregation in a live run is **UNVERIFIED / Mac-side** — it needs worker RESULT records from a cluster | cargo test (aggregation incl. duplicate exclusion); `api_e2e.py` check 7 |
| 19 | Verify PostgreSQL persistence | Verified live — job row, 4 tasks, and lifecycle events confirmed in PostgreSQL by direct SQL; job history survives a browser refresh | PROGRESS.md; browser render |
| 20 | Verify the dashboard displays final results | Verified live — the dashboard showed the job's real final state (FAILED with the real `kubernetes_unavailable` reason) and the result panel correctly shows no fabricated result | Browser render; `api_e2e.py` check 7 |
| 21 | Refresh the browser | Verified live — job and history remain after refresh | Browser render |
| 22 | Verify job history remains available | Verified live — job list shows the submitted jobs with real statuses | Browser render |
| 23 | Submit a second job | Verified live — a second job was submitted via the API in the same run (used for the cancel check) | `api_e2e.py` checks 12–13 |
| 24 | Cancel the second job | Verified live **via the orchestrator-down path, not live worker termination** — see the cancel note below. The immediate-cancel attempt in the API run hit the honest 409 race (see "The one FAIL") | `api_e2e.py` checks 12–13; `day5_cancel_restart.py` (scratch) |
| 25 | Verify worker termination | **UNVERIFIED / Mac-side** — no worker pods exist to terminate without a cluster. Cancellation deletes Jobs by label in the orchestrator code and is unit-tested, but live pod termination was never observed | — |
| 26 | Verify unauthorized users cannot access another user's job | Verified live — cross-user GET job, cross-user cancel, cross-user GET result, and cross-user telemetry all return 404; unauthenticated GET returns 401 | `api_e2e.py` checks 14–18 |

### Notes on steps 18 and 24

- **Step 18 (aggregation):** what was verified live is the honest
  negative path — a failed job has no result (`GET .../result` returns
  404, no fabricated result) and the aggregation logic is covered by
  cargo tests (sums raw hits/samples, never averages; duplicate
  attempts excluded; refuses incomplete or mismatched totals). A
  successful distributed aggregation with real worker results has not
  happened anywhere and is Mac-side.
- **Step 24 (cancel):** the cancel *path* is verified — a job
  submitted while the orchestrator was down stayed QUEUED, the cancel
  request was accepted, and after the orchestrator restarted the job
  ended CANCELLED with no `JOB_FAILED` (see "Orchestrator restart" in
  the failure matrix). What is **not** verified is cancelling a
  *running* job and watching its worker pods terminate — that is step
  25, Mac-side.

## The API-driven run — 18/19 checks passed

`tests/e2e/api_e2e.py` (cleaned driver; the original scratch run was
`/tmp/day5_e2e.py`) drives the API against the live local stack: 19
checks, **18 passed, 1 failed**.

### The one FAIL — a script expectation, not a product bug

The failing check was the immediate cancel of the second job. The
driver expected cancel to return 200/202, but it returned **409 "Job
is already FAILED"**. What happened: the second job failed with
`kubernetes_unavailable` within milliseconds of submission — before
the driver's immediate cancel request arrived — and a terminal job
correctly cannot be cancelled. The 409 is the *correct* behaviour; the
driver's expectation was wrong for a no-cluster environment, where a
job fails essentially instantly. The cleaned driver
(`tests/e2e/api_e2e.py`) accepts 409-already-terminal as an honest
outcome and records which path was taken, instead of failing on it.
The follow-up check still passed: the second job's final status was a
terminal state (FAILED, with the real reason recorded).

## Controlled failure matrix

Reproducible failure scenarios from the spec, with observed outcomes.
The scratch scripts that ran these live in `/tmp/day5_cancel_restart.py`,
`/tmp/day5_dup.py`, `/tmp/day5_telemetry_restart.py`, plus direct
worker runs and the real-browser render.

| Scenario | Outcome | Observed behaviour |
| --- | --- | --- |
| Worker exits with a controlled error | **PASS** | Invalid arguments exit **2** with a descriptive stderr message (6 invalid-input cases verified by hand, all exit 2). A valid 1M-sample run prints CONFIG + 8 PROGRESS + RESULT lines, Pi **3.140748**, exit **0**. Every stdout line parses as JSON. |
| Worker pod terminated during execution | **UNVERIFIED / Mac-side** — no cluster, no pods to terminate. Pod-failure handling exists in the orchestrator monitor (reason recorded on the task, Job retries per `backoffLimit`) and is unit-tested only. | — |
| Job exceeds its configured timeout | **UNVERIFIED / Mac-side** — no cluster, so `activeDeadlineSeconds` has never fired. The timeout path is implemented (monitor marks the task failed with the deadline reason) and unit-tested only. | — |
| Orchestrator restarts during execution | **PASS** | Job submitted while the orchestrator was down stayed **QUEUED**; cancel returned 200 → **CANCELLED**, with **no resurrection after restart** and no `JOB_FAILED` on the cancelled job. A new job submitted after the restart was consumed normally (→ FAILED `kubernetes_unavailable`, proving recovery). Note: queued (unadmitted) jobs are lost if the orchestrator crashes — the FIFO queue is in-memory; see `docs/orchestration.md`. |
| Telemetry service restarts | **PARTIAL at first, then FIXED and verified** | The first restart run exposed a real seeding bug: the telemetry service did not restore its tracked jobs from Django. The bug was found and fixed; after the fix the restart run verified: log line **"Seeded 1 jobs from Django"**, `trackedJobs` restores to **1**, and the job summary returns real data for the known job. (In-memory alerts are regenerated from seeded history, deduplicated by source event id — see `docs/telemetry.md`.) |
| Browser disconnects from SignalR | Covered by the real-browser render: **24/25 checks, 0 console errors**. The one miss was the overview **"Recent alerts" strip** — a timing artifact, not a product bug: alerts for the test user had been lost in telemetry restarts and no new failure event had arrived yet at overview time; the alerts page itself showed the **JobFailed** alert correctly. Reconnection restores job state via REST snapshot + SignalR re-subscribe. | Browser render |
| Duplicate job request delivered | **PASS** | The original `JOB_SUBMITTED` for a known job was fetched from the `COMPUTE_JOBS` stream and republished with the identical payload and a fresh NATS Msg-Id. Django events for the job were unchanged **4 → 4** (no second `JOB_FAILED`, no duplicate tasks). The orchestrator registry dedup and the Django `ProcessedEvent` dedup both held. |
| Duplicate task result delivered | Covered by **cargo aggregation tests** (duplicate attempts excluded — first valid RESULT wins, duplicates ignored and counted). No live duplicate-result delivery was run; a live run needs worker RESULT records from a cluster. | `cargo test` (orchestrator) |
| Pod termination (live) | **UNVERIFIED / Mac-side** — no cluster. | — |
| Job timeout (live) | **UNVERIFIED / Mac-side** — no cluster. | — |

## Real-browser render

The frontend was verified by rendering the app in a real Chromium
browser (Playwright), not by build alone:

- Foundation render: **13/13 checks passed** — register → overview →
  submit a job (1,000,003 samples / 4 workers, exact split
  250001/250001/250001/250000 verified in the preview) → job detail
  (QUEUED, 4 tasks) → job list → logout/login; 0 console errors,
  0 failed requests.
- Telemetry render: **25/25 checks passed** — login → overview →
  submit → job detail shows live SignalR updates ending in the honest
  FAILED state → workers/benchmarks/alerts pages → cross-user job
  detail does not leak (error panel, hub 401); 0 console errors, no
  `access_token` in any request URL.
- Failure-matrix render (after telemetry restarts): **24/25 checks,
  0 console errors** — the single miss is the "Recent alerts" strip
  timing artifact documented in the failure matrix above.

Screenshots live outside the repo (see PROGRESS.md for paths).

## How to re-run

Prerequisites: PostgreSQL, NATS JetStream, Django (:8000), the Rust
orchestrator, and the C# telemetry service (:5000) all running locally
— or, on the Mac, the full stack deployed to the local cluster. The
driver does not start any service itself.

```bash
# From the repo root, with the stack up:
python3 tests/e2e/api_e2e.py
```

Configuration (all optional, with the defaults shown):

```bash
CF_API=http://127.0.0.1:8000 \
CF_TELEMETRY=http://127.0.0.1:5000 \
CF_ORCHESTRATOR=http://127.0.0.1:8081 \
CF_TEST_EMAIL=day5-e2e@computeforge.local \
CF_TEST_PASSWORD='<test-only password>' \
python3 tests/e2e/api_e2e.py
```

- The driver prints `PASS`/`FAIL` per check with a final count and
  exits non-zero on any failure.
- **No-cluster expectation:** when no cluster exists, the driver
  expects the submitted DISTRIBUTED job to end **FAILED** with a
  `kubernetes_unavailable` reason, and reports that honest outcome —
  it does not claim cluster-dependent steps as passed. If a cluster
  *is* present and the job completes, the driver instead verifies the
  result endpoint and Pi accuracy.
- The manual 26-step workflow above is the authoritative record; the
  driver automates the API-checkable subset of it. Steps 1, 5, 6, 15,
  16, and 25 cannot be automated without a cluster and remain manual,
  Mac-side steps.
- Test credentials are only ever read from environment variables, with
  safe defaults clearly marked as test-only. No hardcoded secrets.
