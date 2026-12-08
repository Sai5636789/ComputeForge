"""Algorithms endpoint: what the platform can execute."""

from rest_framework.decorators import api_view, permission_classes
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response

from .algorithms import ALGORITHMS


@api_view(["GET"])
@permission_classes([IsAuthenticated])
def algorithms(request):
    """GET /api/v1/algorithms — list supported workloads and their state."""
    return Response({"algorithms": list(ALGORITHMS.values())})
