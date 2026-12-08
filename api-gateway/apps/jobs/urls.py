"""Job URL routes."""

from django.urls import include, path
from rest_framework.routers import DefaultRouter

from .views import JobViewSet

router = DefaultRouter(trailing_slash=False)
router.register(r"jobs", JobViewSet, basename="jobs")

urlpatterns = [
    path("", include(router.urls)),
]
