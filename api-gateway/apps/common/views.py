"""Health endpoint: database connectivity and NATS reachability."""

import logging

from django.db import connection
from django.http import JsonResponse

logger = logging.getLogger(__name__)


def health(request):
    """GET /health — unauthenticated liveness/readiness probe."""
    checks = {"database": "unknown", "nats": "unknown"}
    try:
        with connection.cursor() as cursor:
            cursor.execute("SELECT 1")
        checks["database"] = "ok"
    except Exception as exc:  # noqa: BLE001 - health must never raise
        checks["database"] = f"error: {exc}"
    try:
        from apps.events.nats_client import nats_status

        checks["nats"] = nats_status()
    except Exception as exc:  # noqa: BLE001 - health must never raise
        checks["nats"] = f"error: {exc}"
    overall = "ok" if all(v == "ok" for v in checks.values()) else "degraded"
    return JsonResponse(
        {"status": overall, "checks": checks},
        status=200 if overall == "ok" else 503,
    )
