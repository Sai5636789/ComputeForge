"""ComputeForge API URL configuration."""

from django.contrib import admin
from django.urls import include, path

from apps.common.views import health

urlpatterns = [
    path("admin/", admin.site.urls),
    path("health", health, name="health"),
    path("api/v1/auth/", include("apps.accounts.urls")),
    path("api/v1/", include("apps.jobs.urls")),
    path("api/v1/", include("apps.results.urls")),
    path("api/v1/algorithms", include("apps.workloads.urls")),
]
