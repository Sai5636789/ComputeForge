"""Cleaned API end-to-end driver for ComputeForge.

Drives the real API against the live local stack (Django + PostgreSQL +
NATS + Rust orchestrator + C# telemetry) and records PASS/FAIL per
check, with a final count. Exits non-zero if any check fails.

Honesty rule: this driver must NOT claim cluster-dependent steps as
passed. When no Kubernetes cluster exists, the orchestrator health
endpoint reports ``kubernetes: unavailable`` and a submitted
DISTRIBUTED job honestly ends FAILED with a ``kubernetes_unavailable``
reason — the driver expects and reports exactly that outcome. If a
cluster IS present and the job completes, the driver verifies the
result endpoint and Pi accuracy instead. Cluster-dependent steps
(cluster start, worker image load, Kubernetes Job creation, worker
execution, worker termination on cancel) are covered by the manual
26-step workflow in tests/e2e/README.md, not by this driver.

Usage (stack must already be running; the driver starts nothing)::

    python3 tests/e2e/api_e2e.py

Configuration — all via environment variables, all optional::

    CF_API            Django API base URL (default http://127.0.0.1:8000)
    CF_TELEMETRY      Telemetry service base URL (default http://127.0.0.1:5000)
    CF_ORCHESTRATOR   Orchestrator health URL (default http://127.0.0.1:8081)
    CF_TEST_EMAIL     Test user email (default e2e@computeforge.local)
    CF_TEST_PASSWORD  Test user password (default "e2e-test-password-123")
    CF_TEST_EMAIL2    Second test user email (default e2e-b@computeforge.local)

The defaults are TEST-ONLY credentials for a throwaway local test
account. No hardcoded secrets: override the passwords via the
environment when running against a shared environment, and never reuse
a real account password here.

Python 3 standard library only (urllib). No third-party packages.
"""

import json
import math
import os
import sys
import time
import urllib.error
import urllib.request

API = os.environ.get("CF_API", "http://127.0.0.1:8000").rstrip("/")
TELEMETRY = os.environ.get("CF_TELEMETRY", "http://127.0.0.1:5000").rstrip("/")
ORCHESTRATOR = os.environ.get("CF_ORCHESTRATOR", "http://127.0.0.1:8081").rstrip("/")

# TEST-ONLY defaults for throwaway local test accounts. Override via
# environment; never put a real password here.
TEST_EMAIL = os.environ.get("CF_TEST_EMAIL", "e2e@computeforge.local")
TEST_PASSWORD = os.environ.get("CF_TEST_PASSWORD", "e2e-test-password-123")
TEST_EMAIL2 = os.environ.get("CF_TEST_EMAIL2", "e2e-b@computeforge.local")

SAMPLES = 1_000_000
SEED = 42
WORKERS = 4

CHECKS = []


def note(label, passed, detail=""):
    """Record one check and print its outcome."""
    CHECKS.append((label, passed, detail))
    status = "PASS" if passed else "FAIL"
    print(f"[{status}] {label}" + (f" — {detail}" if detail else ""))


def req(method, url, token=None, body=None):
    """One HTTP request. Returns (status, parsed_json_or_dict)."""
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(url, data=data, method=method)
    request.add_header("Content-Type", "application/json")
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(request, timeout=15) as resp:
            return resp.status, json.loads(resp.read() or b"{}")
    except urllib.error.HTTPError as exc:
        raw = exc.read()
        try:
            return exc.code, json.loads(raw or b"{}")
        except Exception:
            return exc.code, {"raw": raw[:200].decode(errors="replace")}
    except Exception as exc:  # connection refused, timeout, ...
        return 0, {"error": str(exc)}


def login(email, password):
    status, body = req(
        "POST", f"{API}/api/v1/auth/login",
        body={"email": email, "password": password},
    )
    assert status == 200, f"login failed for {email}: {status} {body}"
    return body["access"]


def register_or_login(email, password, name):
    """Register the test user; a 400 means it already exists, then log in."""
    status, body = req(
        "POST", f"{API}/api/v1/auth/register",
        body={"name": name, "email": email, "password": password},
    )
    if status == 201:
        note(f"register {email}", True, f"201 {body.get('email') or body.get('id')}")
    elif status == 400:
        note(f"register {email}", True, "already exists (400), logging in")
    else:
        note(f"register {email}", False, f"{status} {body}")
        return None
    return login(email, password)


def job_body(name, samples=SAMPLES, seed=SEED, mode="DISTRIBUTED",
             workers=WORKERS, threads=2):
    return {
        "name": name,
        "algorithm": "MONTE_CARLO_PI",
        "parameters": {"samples": samples, "seed": seed},
        "execution": {
            "mode": mode, "workers": workers, "threadsPerWorker": threads,
            "cpuRequestMillicores": 250, "cpuLimitMillicores": 1000,
            "memoryRequestMiB": 64, "memoryLimitMiB": 256,
            "maxRetries": 2, "timeoutSeconds": 300,
        },
    }


def get_job(token, job_id):
    _, job = req("GET", f"{API}/api/v1/jobs/{job_id}", token=token)
    return job


def get_events(token, job_id):
    _, events = req("GET", f"{API}/api/v1/jobs/{job_id}/events", token=token)
    event_list = events if isinstance(events, list) else events.get("results", events)
    return [e.get("eventType") or e.get("event_type") for e in event_list]


def wait_terminal(token, job_id, timeout_s=60):
    """Poll until the job reaches a terminal state. Returns (status, job)."""
    job = {}
    for _ in range(int(timeout_s / 2)):
        time.sleep(2)
        job = get_job(token, job_id)
        if job.get("status") in ("FAILED", "COMPLETED", "CANCELLED", "TIMED_OUT"):
            break
    return job.get("status"), job


def main():
    # --- 0. Orchestrator health: establishes whether a cluster exists.
    status, health = req("GET", f"{ORCHESTRATOR}/health")
    cluster = None
    if status == 200:
        cluster = health.get("kubernetes") == "ok"
        note("orchestrator /health reachable", True,
             f"kubernetes={health.get('kubernetes')} "
             f"nats={health.get('nats')} tracked_jobs={health.get('tracked_jobs')}")
    else:
        note("orchestrator /health reachable", False,
             f"HTTP {status} {health}")
        cluster = False  # verdict checks below will fail honestly, not silently

    if cluster is None:
        cluster = False
    print(f"Cluster present: {cluster} "
          f"({'expecting COMPLETED + result' if cluster else 'expecting FAILED kubernetes_unavailable'})")

    # --- 1. Register + log in the test user. ---
    token = register_or_login(TEST_EMAIL, TEST_PASSWORD, "E2E Test")
    if token is None:
        print("Cannot continue without a login.")
        return 1
    note("login", True, "JWT obtained")

    # --- 2. Submit a DISTRIBUTED Monte Carlo job. ---
    status, job = req("POST", f"{API}/api/v1/jobs", token=token,
                      body=job_body("e2e-distributed"))
    if status not in (200, 201):
        note("submit DISTRIBUTED job 1M/4 workers", False, f"{status} {job}")
        return finish()
    job_id = job["id"]
    note("submit DISTRIBUTED job 1M/4 workers", True,
         f"job {job_id} status={job.get('status')}")

    # --- 3. Partitioning: exact totals, distinct per-partition seeds. ---
    status, tasks = req("GET", f"{API}/api/v1/jobs/{job_id}/tasks", token=token)
    task_list = tasks if isinstance(tasks, list) else tasks.get("results", tasks)
    total = sum(t.get("samples", 0) for t in task_list)
    seeds = [t.get("seed") for t in task_list]
    note("partitioning: 4 tasks, exact total, distinct seeds",
         len(task_list) == 4 and total == SAMPLES and len(set(seeds)) == 4
         and set(seeds) == {SEED + i for i in range(WORKERS)},
         f"tasks={len(task_list)} total={total} seeds={seeds}")

    # --- 4. Wait for the orchestrator verdict. ---
    verdict, job = wait_terminal(token, job_id)
    reason = job.get("failureReason") or job.get("failure_reason") or ""
    if cluster:
        note("orchestrator verdict (cluster present: expect COMPLETED)",
             verdict == "COMPLETED", f"status={verdict} reason={reason}")
    else:
        note("orchestrator verdict (no cluster: expect FAILED kubernetes_unavailable)",
             verdict == "FAILED" and "kubernetes" in str(reason).lower(),
             f"status={verdict} reason={reason}")

    # --- 5. Lifecycle events persisted in PostgreSQL. ---
    types = get_events(token, job_id)
    if cluster:
        note("lifecycle events persisted in Postgres",
             "JOB_SUBMITTED" in types and "JOB_COMPLETED" in types,
             f"events={types}")
    else:
        note("lifecycle events persisted in Postgres",
             "JOB_SUBMITTED" in types and "JOB_FAILED" in types,
             f"events={types}")

    # --- 6. Result endpoint: no fabricated result for a failed job. ---
    status, result = req("GET", f"{API}/api/v1/jobs/{job_id}/result", token=token)
    if cluster:
        pi_ok = (status == 200
                 and abs(result.get("estimatedPi", 0) - math.pi) < 0.01
                 and result.get("samples") == SAMPLES)
        note("result endpoint for completed job (expect 200, accurate Pi)",
             pi_ok, f"HTTP {status} pi={result.get('estimatedPi')} "
             f"samples={result.get('samples')}")
    else:
        note("result endpoint for failed job (expect 404, no fabricated result)",
             status == 404, f"HTTP {status}")

    # --- 7. Telemetry REST endpoints return real data. ---
    for path in ("", "/timeline", "/summary", "/alerts"):
        status, body = req("GET", f"{TELEMETRY}/api/v1/telemetry/jobs/{job_id}{path}",
                           token=token)
        note(f"telemetry GET {path or '/'}", status == 200,
             f"HTTP {status} keys={list(body)[:6] if isinstance(body, dict) else type(body)}")

    # --- 8. Second job + cancel. ---
    # NOTE: on a clusterless stack the job fails with kubernetes_unavailable
    # within milliseconds, so an immediate cancel can legitimately arrive
    # after the job is already terminal and correctly return 409 "Job is
    # already FAILED". That is honest behaviour, not a product bug, and the
    # driver accepts it — recording which path was taken.
    status, job2 = req("POST", f"{API}/api/v1/jobs", token=token,
                       body=job_body("e2e-cancel", seed=7, mode="SEQUENTIAL",
                                     workers=1, threads=1))
    if status not in (200, 201):
        note("submit second job", False, f"{status} {job2}")
        return finish()
    job2_id = job2["id"]
    note("submit second job", True, f"job {job2_id}")

    status, cancel = req("POST", f"{API}/api/v1/jobs/{job2_id}/cancel", token=token)
    cancel_body = str(cancel)
    if status in (200, 202):
        note("cancel second job (accepted)", True,
             f"HTTP {status} {cancel_body[:120]}")
        time.sleep(4)
        final2, _ = wait_terminal(token, job2_id, timeout_s=20)
        note("second job final status after cancel",
             final2 in ("CANCELLED", "CANCELLING"),
             f"status={final2}")
    elif status == 409 and "already" in cancel_body.lower() and "failed" in cancel_body.lower():
        note("cancel second job (409: already terminal — honest outcome)",
             True, f"HTTP 409 {cancel_body[:120]}")
        final2, job2_now = wait_terminal(token, job2_id, timeout_s=10)
        note("second job final status after cancel race",
             final2 == "FAILED",
             f"status={final2} reason={(job2_now.get('failureReason') or '')[:80]}")
    else:
        note("cancel second job", False, f"HTTP {status} {cancel_body[:160]}")

    # --- 9. Cross-user access must 404 (ownership is enforced, never 403). ---
    token2 = register_or_login(TEST_EMAIL2, TEST_PASSWORD, "E2E Test Two")
    if token2 is None:
        note("second test user login", False, "cannot continue cross-user checks")
    else:
        for method, url, label in [
            ("GET", f"{API}/api/v1/jobs/{job_id}", "cross-user GET job"),
            ("POST", f"{API}/api/v1/jobs/{job_id}/cancel", "cross-user cancel"),
            ("GET", f"{API}/api/v1/jobs/{job_id}/result", "cross-user GET result"),
            ("GET", f"{TELEMETRY}/api/v1/telemetry/jobs/{job_id}", "cross-user telemetry"),
        ]:
            status, _ = req(method, url, token=token2)
            note(f"{label} (expect 404)", status == 404, f"HTTP {status}")

    # --- 10. Unauthenticated access must 401. ---
    status, _ = req("GET", f"{API}/api/v1/jobs/{job_id}")
    note("unauthenticated GET job (expect 401)", status == 401, f"HTTP {status}")

    # --- 11. Validation caps: oversize sample count rejected. ---
    status, _ = req("POST", f"{API}/api/v1/jobs", token=token,
                    body=job_body("e2e-too-big", samples=2_000_000_000, seed=1))
    note("oversize samples rejected (expect 400)", status == 400, f"HTTP {status}")

    print()
    print(f"E2E JOB IDS: {job_id} {job2_id}")
    return finish()


def finish():
    fails = [c for c in CHECKS if not c[1]]
    print(f"TOTAL: {len(CHECKS)} checks, {len(fails)} FAIL")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
