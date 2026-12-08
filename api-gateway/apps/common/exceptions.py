"""Centralized API error handling.

Every error response has the same shape:
{"error": {"code": str, "message": str, "details": {...}, "request_id": str}}
"""

import logging
import uuid

from rest_framework import status
from rest_framework.response import Response
from rest_framework.views import exception_handler

logger = logging.getLogger(__name__)


def api_exception_handler(exc, context):
    """Convert DRF exceptions into the standard error envelope."""
    response = exception_handler(exc, context)
    request_id = str(uuid.uuid4())
    if response is not None:
        detail = response.data
        if isinstance(detail, dict) and "detail" in detail:
            message = str(detail["detail"])
            details = {}
        else:
            message = "Validation failed."
            details = detail if isinstance(detail, dict) else {"errors": detail}
        response.data = {
            "error": {
                "code": _code_for_status(response.status_code),
                "message": message,
                "details": details,
                "request_id": request_id,
            }
        }
        return response
    logger.exception("Unhandled exception", extra={"request_id": request_id})
    return Response(
        {
            "error": {
                "code": "internal_error",
                "message": "An unexpected error occurred.",
                "details": {},
                "request_id": request_id,
            }
        },
        status=status.HTTP_500_INTERNAL_SERVER_ERROR,
    )


def _code_for_status(status_code):
    return {
        400: "validation_error",
        401: "unauthenticated",
        403: "forbidden",
        404: "not_found",
        405: "method_not_allowed",
        409: "conflict",
        422: "unprocessable",
        429: "rate_limited",
    }.get(status_code, "error")
