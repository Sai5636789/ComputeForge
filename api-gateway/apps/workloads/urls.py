"""Workloads URL routes."""

from django.urls import path

from .views import algorithms

urlpatterns = [
    path("", algorithms, name="algorithms"),
]
