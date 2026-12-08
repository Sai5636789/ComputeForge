"""NATS JetStream client for Django.

Django is synchronous; nats-py is async. Each publish runs on a fresh
event loop via asyncio.run(). Connection setup on localhost is fast
enough for Day 1 volumes; a persistent publisher lands with the
outbox/reconciliation work.
"""

import asyncio
import json
import logging
import uuid
from datetime import datetime, timezone

import jsonschema
import nats
from django.conf import settings

logger = logging.getLogger(__name__)

SCHEMA_PATH = settings.BASE_DIR.parent / "shared-contracts" / "events" / "lifecycle-event.schema.json"

JOB_SUBJECTS = [
    settings.NATS_SUBJECT_JOB_SUBMIT,
    settings.NATS_SUBJECT_JOB_CANCEL,
]
EVENT_SUBJECTS = [
    settings.NATS_SUBJECT_JOB_LIFECYCLE,
    settings.NATS_SUBJECT_TASK_LIFECYCLE,
    settings.NATS_SUBJECT_TASK_PROGRESS,
    settings.NATS_SUBJECT_ALERTS,
]


def build_event(event_type, job_id, payload, task_id=None, source="django", attempt=None):
    """Build a versioned lifecycle event envelope and validate it."""
    with open(SCHEMA_PATH, encoding="utf-8") as f:
        schema = json.load(f)
    event = {
        "schemaVersion": 1,
        "eventId": str(uuid.uuid4()),
        "eventType": event_type,
        "jobId": str(job_id),
        "timestamp": datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"),
        "source": source,
        "payload": payload,
    }
    if task_id is not None:
        event["taskId"] = str(task_id)
    if attempt is not None:
        event["attempt"] = attempt
    jsonschema.validate(event, schema)
    return event


async def _ensure_streams(js):
    for name, subjects in (
        (settings.NATS_STREAM_JOBS, JOB_SUBJECTS),
        (settings.NATS_STREAM_EVENTS, EVENT_SUBJECTS),
    ):
        try:
            await js.stream_info(name)
        except Exception:  # noqa: BLE001 - stream missing is the normal path
            await js.add_stream(name=name, subjects=subjects)
            logger.info("Created JetStream stream %s", name)


async def _publish(subject, event):
    # Bounded connect: a dead NATS must fail fast so the caller can fall
    # back to the outbox instead of hanging on reconnect retries.
    nc = await nats.connect(
        settings.NATS_URL,
        connect_timeout=2,
        max_reconnect_attempts=2,
        reconnect_time_wait=0.5,
    )
    try:
        js = nc.jetstream()
        await _ensure_streams(js)
        await js.publish(
            subject,
            json.dumps(event).encode("utf-8"),
            headers={"Nats-Msg-Id": event["eventId"]},
        )
    finally:
        await nc.close()


def publish_event(subject, event):
    """Publish one validated event to JetStream. Raises on failure."""
    asyncio.run(_publish(subject, event))
    logger.info(
        "Published %s for job %s to %s",
        event["eventType"],
        event["jobId"],
        subject,
    )


def nats_status():
    """Short-lived connectivity probe for /health. Returns 'ok' or an error."""

    async def _probe():
        nc = await nats.connect(
            settings.NATS_URL,
            connect_timeout=2,
            max_reconnect_attempts=0,
        )
        try:
            js = nc.jetstream()
            await js.stream_info(settings.NATS_STREAM_JOBS)
        finally:
            await nc.close()

    try:
        asyncio.run(_probe())
        return "ok"
    except Exception as exc:  # noqa: BLE001 - health reports, never raises
        return f"error: {exc}"
