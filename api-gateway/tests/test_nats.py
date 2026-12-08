"""NATS integration tests against a real local NATS server.

These tests need nats-server running on 127.0.0.1:4222 with JetStream.
They are skipped when the server is unreachable, so the suite stays
green on machines without NATS — the Django-side outbox test in
test_jobs.py covers the failure path instead.
"""

import socket

import pytest

from apps.events.nats_client import build_event


def nats_reachable():
    try:
        with socket.create_connection(("127.0.0.1", 4222), timeout=1):
            return True
    except OSError:
        return False


pytestmark = pytest.mark.django_db


def test_build_event_rejects_bad_type():
    import jsonschema

    with pytest.raises(jsonschema.ValidationError):
        build_event(
            "NOT_A_REAL_EVENT",
            "00000000-0000-0000-0000-000000000001",
            {},
        )


@pytest.mark.skipif(
    not nats_reachable(), reason="NATS server not running on 127.0.0.1:4222"
)
def test_publish_and_consume_job_submitted():
    """Publish a real JOB_SUBMITTED and read it back from JetStream."""
    import asyncio
    import json
    import uuid

    import nats

    from apps.events.nats_client import _publish

    async def consume():
        nc = await nats.connect("nats://127.0.0.1:4222", connect_timeout=5)
        try:
            js = nc.jetstream()
            # Ensure the stream exists (idempotent), then subscribe for NEW
            # messages only, so older JOB_SUBMITTED records from earlier
            # test runs are not delivered.
            try:
                await js.add_stream(
                    name="COMPUTE_JOBS",
                    subjects=[
                        "computeforge.commands.jobs.submit",
                        "computeforge.commands.jobs.cancel",
                    ],
                )
            except Exception:  # noqa: BLE001 - stream already exists
                pass
            sub = await js.subscribe(
                "computeforge.commands.jobs.submit",
                durable=f"test-consumer-day1-{uuid.uuid4().hex[:8]}",
                deliver_policy="new",
            )
            event = build_event(
                "JOB_SUBMITTED",
                "00000000-0000-0000-0000-000000000001",
                {"name": "integration probe", "taskCount": 1},
            )
            await _publish("computeforge.commands.jobs.submit", event)
            msg = await sub.next_msg(timeout=10)
            assert msg is not None
            await msg.ack()
            received = json.loads(msg.data.decode("utf-8"))
            assert received["eventId"] == event["eventId"]
            assert received["eventType"] == "JOB_SUBMITTED"
        finally:
            await nc.close()

    asyncio.run(consume())


def test_build_event_rejects_bad_type():
    import jsonschema

    with pytest.raises(jsonschema.ValidationError):
        build_event(
            "NOT_A_REAL_EVENT",
            "00000000-0000-0000-0000-000000000001",
            {},
        )
