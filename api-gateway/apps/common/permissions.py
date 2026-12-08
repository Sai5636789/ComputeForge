"""Object-level ownership: a user may only touch their own records.

Cross-user access answers 404 (via get_object_or_404 on an owner-scoped
queryset in the views), never 403 — this permission is a second line of
defence for object access.
"""

from rest_framework import permissions


class IsOwner(permissions.BasePermission):
    """Allow only the owner of an object."""

    def has_object_permission(self, request, view, obj):
        owner = getattr(obj, "owner", None)
        if owner is None:
            owner = getattr(getattr(obj, "job", None), "owner", None)
        return owner == request.user
