//! Publishing normalized lifecycle events to NATS JetStream.
//!
//! The orchestrator publishes to the `COMPUTE_EVENTS` stream:
//! - job lifecycle → `computeforge.events.jobs.lifecycle`
//! - task lifecycle → `computeforge.events.tasks.lifecycle`
//! - task progress → `computeforge.events.tasks.progress`
//! - alerts → `computeforge.events.alerts`
//!
//! Every event carries `Nats-Msg-Id: <eventId>` so JetStream deduplicates
//! accidental re-publishes. The per-job sequence counter is monotonic
//! within one orchestrator process; Django stores the sequence as given
//! and orders events by arrival.

use std::collections::HashMap;
use std::sync::Mutex;

use async_nats::jetstream::Context;
use tracing::{info, warn};
use uuid::Uuid;

use crate::contracts::LifecycleEvent;

pub const SUBJECT_JOB_LIFECYCLE: &str = "computeforge.events.jobs.lifecycle";
pub const SUBJECT_TASK_LIFECYCLE: &str = "computeforge.events.tasks.lifecycle";
pub const SUBJECT_TASK_PROGRESS: &str = "computeforge.events.tasks.progress";
pub const SUBJECT_ALERTS: &str = "computeforge.events.alerts";

/// Publishes versioned lifecycle events. Holds one JetStream context and
/// a per-job sequence counter.
pub struct EventPublisher {
    js: Context,
    sequences: Mutex<HashMap<Uuid, u64>>,
}

impl EventPublisher {
    pub fn new(js: Context) -> Self {
        Self {
            js,
            sequences: Mutex::new(HashMap::new()),
        }
    }

    fn next_sequence(&self, job_id: Uuid) -> u64 {
        let mut map = self.sequences.lock().unwrap();
        let next = map.get(&job_id).copied().unwrap_or(0);
        map.insert(job_id, next + 1);
        next
    }

    /// Publish one event to the subject for its type. Returns the
    /// eventId on success. A publish failure is an error the caller must
    /// handle — events are not silently dropped.
    pub async fn publish(
        &self,
        event_type: &str,
        job_id: Uuid,
        task_id: Option<Uuid>,
        attempt: Option<u32>,
        payload: serde_json::Value,
    ) -> anyhow::Result<Uuid> {
        let subject = subject_for(event_type);
        let sequence = self.next_sequence(job_id);
        let event = LifecycleEvent::new(event_type, job_id, task_id, attempt, sequence, payload);
        let event_id = event.event_id;
        let bytes = serde_json::to_vec(&event)?;
        let mut headers = async_nats::HeaderMap::new();
        headers.insert("Nats-Msg-Id", event_id.to_string().as_str());
        self.js
            .publish_with_headers(subject, headers, bytes.into())
            .await?;
        info!(
            event_type = %event_type,
            job_id = %job_id,
            sequence,
            "published lifecycle event"
        );
        Ok(event_id)
    }

    /// Best-effort publish: logs a warning instead of failing the
    /// caller. Used only for terminal/cancellation events where a
    /// publish failure must not mask the outcome itself.
    pub async fn publish_best_effort(
        &self,
        event_type: &str,
        job_id: Uuid,
        task_id: Option<Uuid>,
        attempt: Option<u32>,
        payload: serde_json::Value,
    ) {
        if let Err(e) = self
            .publish(event_type, job_id, task_id, attempt, payload)
            .await
        {
            warn!(
                event_type = %event_type,
                job_id = %job_id,
                error = %e,
                "failed to publish lifecycle event"
            );
        }
    }
}

/// Route an event type to its subject.
pub fn subject_for(event_type: &str) -> &'static str {
    match event_type {
        "TASK_PROGRESS" => SUBJECT_TASK_PROGRESS,
        "ALERT_CREATED" => SUBJECT_ALERTS,
        "TASK_CREATED" | "TASK_STARTED" | "TASK_COMPLETED" | "TASK_FAILED" | "TASK_RETRYING" => {
            SUBJECT_TASK_LIFECYCLE
        }
        _ => SUBJECT_JOB_LIFECYCLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn subjects_route_correctly() {
        assert_eq!(subject_for("JOB_STARTED"), SUBJECT_JOB_LIFECYCLE);
        assert_eq!(subject_for("JOB_COMPLETED"), SUBJECT_JOB_LIFECYCLE);
        assert_eq!(subject_for("JOB_CANCELLED"), SUBJECT_JOB_LIFECYCLE);
        assert_eq!(subject_for("TASK_CREATED"), SUBJECT_TASK_LIFECYCLE);
        assert_eq!(subject_for("TASK_FAILED"), SUBJECT_TASK_LIFECYCLE);
        assert_eq!(subject_for("TASK_PROGRESS"), SUBJECT_TASK_PROGRESS);
        assert_eq!(subject_for("ALERT_CREATED"), SUBJECT_ALERTS);
    }

    #[test]
    fn event_envelope_shape() {
        let job_id = Uuid::new_v4();
        let event = LifecycleEvent::new(
            "TASK_PROGRESS",
            job_id,
            Some(Uuid::new_v4()),
            Some(1),
            7,
            json!({"completedSamples": 500, "totalSamples": 1000, "progress": 50.0}),
        );
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["schemaVersion"], 1);
        assert_eq!(value["eventType"], "TASK_PROGRESS");
        assert_eq!(value["jobId"], job_id.to_string());
        assert_eq!(value["sequence"], 7);
        assert_eq!(value["attempt"], 1);
        assert_eq!(value["source"], "orchestrator");
        assert!(value["eventId"].as_str().is_some());
        assert!(value["timestamp"].as_str().is_some());
    }
}
