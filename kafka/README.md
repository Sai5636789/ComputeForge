# Kafka (design/config only — not live, not integrated)

ComputeForge events run on **NATS JetStream** today. This folder documents
what a Kafka variant would look like: a local KRaft single-broker compose
file and a topic/consumer-group layout mirroring the NATS streams
(`COMPUTE_JOBS`, `COMPUTE_EVENTS`), keeping the same rules — key by job_id,
manual commits, dedupe by event id, DLQ for poison messages.

Honest status: no broker was started for this change, no producer/consumer
code exists, and no managed Kafka (MSK/Confluent Cloud) account is in use.
Treat this as a migration sketch, not an integration.
