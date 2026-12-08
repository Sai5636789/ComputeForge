"""Results URL routes."""

from django.urls import path

from .views import job_result

urlpatterns = [
    path("jobs/<uuid:job_id>/result", job_result, name="job-result"),
]
