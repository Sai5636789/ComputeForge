"""Consume orchestrator lifecycle events from NATS JetStream.

Durable pull consumer `django-lifecycle` on the COMPUTE_EVENTS stream
(deliver_policy NEW: only events published after this consumer first
starts). Each message is applied via `apps.jobs.lifecycle.apply_event`
and acknowledged only after it is applied or recorded as processed;
unexpected errors leave the message unacknowledged so JetStream
redelivers it (max 5 deliveries, then it is dead-lettered by the
stream's default policy).

Run as a separate process from the web server:
    python manage.py consume_events
"""

import asyncio
import json
import logging
import signal

import nats
from asgiref.sync import sync_to_async
from django.conf import settings
from django.core.management.base import BaseCommand
from nats.js.api import ConsumerConfig, DeliverPolicy

from apps.jobs.lifecycle import apply_event

logger = logging.getLogger(__name__)

CONSUMER_NAME = "django-lifecycle"
EVENT_SUBJECT_WILDCARD = "computeforge.events.>"
MAX_RECONNECT_ATTEMPTS = 30
RECONNECT_BACKOFF_SECS = 30


class Command(BaseCommand):
    help = "Consume orchestrator lifecycle events and apply them to job records."

    def handle(self, *args, **options):
        asyncio.run(self._run())

    async def _run(self):
        for attempt in range(1, MAX_RECONNECT_ATTEMPTS + 1):
            try:
                await self._consume_forever()
                return
            except (asyncio.CancelledError, KeyboardInterrupt):
                raise
            except Exception as exc:  # noqa: BLE001 - reconnect loop must survive NATS outages
                logger.warning(
                    "lifecycle consumer connection failed (attempt %d/%d): %s",
                    attempt,
                    MAX_RECONNECT_ATTEMPTS,
                    exc,
                )
                if attempt == MAX_RECONNECT_ATTEMPTS:
                    raise
                await asyncio.sleep(min(RECONNECT_BACKOFF_SECS, 2 * attempt))
        raise RuntimeError("lifecycle consumer could not connect to NATS")

    async def _consume_forever(self):
        nc = await nats.connect(
            settings.NATS_URL,
            connect_timeout=5,
            max_reconnect_attempts=0,
        )
        try:
            js = nc.jetstream()
            sub = await js.pull_subscribe(
                EVENT_SUBJECT_WILDCARD,
                durable=CONSUMER_NAME,
                stream=settings.NATS_STREAM_EVENTS,
                config=ConsumerConfig(deliver_policy=DeliverPolicy.NEW),
            )
            logger.info("lifecycle consumer subscribed (durable %s)", CONSUMER_NAME)
            stop = asyncio.Event()
            loop = asyncio.get_running_loop()
            for sig in (signal.SIGINT, signal.SIGTERM):
                loop.add_signal_handler(sig, stop.set)
            while not stop.is_set():
                try:
                    messages = await sub.fetch(10, timeout=5)
                except asyncio.TimeoutError:
                    continue
                for msg in messages:
                    await self._handle_message(msg)
        finally:
            await nc.close()

    async def _handle_message(self, msg):
        try:
            event = json.loads(msg.data.decode("utf-8"))
        except (ValueError, UnicodeDecodeError) as exc:
            logger.warning("ignoring unparseable lifecycle message: %s", exc)
            await msg.ack()
            return
        try:
            outcome = await sync_to_async(apply_event, thread_sensitive=False)(event)
        except Exception:
            # Unexpected error: do NOT ack, so JetStream redelivers.
            logger.exception(
                "lifecycle apply failed for %s, leaving unacknowledged",
                event.get("eventId"),
            )
            return
        logger.info(
            "lifecycle event %s for job %s: %s",
            event.get("eventType"),
            event.get("jobId"),
            outcome,
        )
        await msg.ack()
