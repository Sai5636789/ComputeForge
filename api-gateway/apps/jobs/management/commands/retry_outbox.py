"""Retry unpublished outbox events.

Reconciliation for failed NATS publications: replays PENDING outbox
rows in creation order. A row is marked SENT only after JetStream
acknowledges; failures increment attempts and keep the row PENDING.
"""

import logging

from django.core.management.base import BaseCommand

from apps.events.nats_client import publish_event
from apps.jobs.models import OutboxEvent

logger = logging.getLogger(__name__)


class Command(BaseCommand):
    help = "Retry pending outbox publications to NATS JetStream."

    def handle(self, *args, **options):
        pending = OutboxEvent.objects.filter(status="PENDING").order_by("created_at")
        sent, failed = 0, 0
        for row in pending:
            row.attempts += 1
            try:
                publish_event(row.subject, row.payload)
                row.status = "SENT"
                row.last_error = ""
                sent += 1
            except Exception as exc:  # noqa: BLE001 - one bad row must not stop the batch
                row.last_error = str(exc)
                failed += 1
                logger.warning("Outbox retry failed for %s: %s", row.id, exc)
            row.save(update_fields=["status", "attempts", "last_error", "updated_at"])
        self.stdout.write(f"Outbox retry: {sent} sent, {failed} failed.")
