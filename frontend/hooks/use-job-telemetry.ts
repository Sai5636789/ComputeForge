// Live job telemetry hook: REST snapshot + SignalR updates.
//
// The telemetry REST endpoint is the source of truth (full state
// recovery after reconnect); SignalR pushes incremental updates into
// the same React Query cache. While SignalR is connected, polling
// stops — no fake progress timers, no synthetic updates.

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";

import {
  getSignalRConnection,
  subscribeToJob,
  unsubscribeFromJob,
  useSignalRStore,
} from "@/lib/signalr";
import { getTelemetryJob, getTelemetryTimeline } from "@/lib/telemetry";
import type { TelemetryEvent, TelemetryJob } from "@/types/telemetry";

const TERMINAL = ["COMPLETED", "FAILED", "CANCELLED", "TIMED_OUT"];

export function useJobTelemetry(jobId: string) {
  const queryClient = useQueryClient();
  const signalRState = useSignalRStore((s) => s.state);
  const handlersRef = useRef(false);

  const jobQuery = useQuery({
    queryKey: ["telemetry-job", jobId],
    queryFn: () => getTelemetryJob(jobId),
    // Poll only while SignalR is not live and the job is not terminal.
    refetchInterval: (query) => {
      const data = query.state.data as TelemetryJob | undefined;
      const live = useSignalRStore.getState().state === "connected";
      if (live) return false;
      return data && !TERMINAL.includes(data.status) ? 3000 : false;
    },
    retry: false,
  });

  const timelineQuery = useQuery({
    queryKey: ["telemetry-timeline", jobId],
    queryFn: () => getTelemetryTimeline(jobId),
    refetchInterval: (query) => {
      const job = jobQuery.data;
      const live = useSignalRStore.getState().state === "connected";
      if (live) return false;
      return job && !TERMINAL.includes(job.status) ? 5000 : false;
    },
    retry: false,
  });

  useEffect(() => {
    let cancelled = false;

    const onJobStatus = (payload: TelemetryJob) => {
      queryClient.setQueryData(["telemetry-job", jobId], payload);
      void queryClient.invalidateQueries({ queryKey: ["telemetry-timeline", jobId] });
    };
    const onTask = (payload: TelemetryJob) => {
      queryClient.setQueryData(["telemetry-job", jobId], payload);
    };
    const onAlert = () => {
      void queryClient.invalidateQueries({ queryKey: ["telemetry-alerts", jobId] });
    };

    const attach = async () => {
      try {
        await subscribeToJob(jobId);
        if (cancelled) return;
        const conn = getSignalRConnection();
        if (conn && !handlersRef.current) {
          handlersRef.current = true;
          conn.on("JobStatusChanged", onJobStatus);
          conn.on("TaskStatusChanged", onTask);
          conn.on("TaskProgressUpdated", onTask);
          conn.on("JobCompleted", onJobStatus);
          conn.on("JobFailed", onJobStatus);
          conn.on("JobCancelled", onJobStatus);
          conn.on("AlertCreated", onAlert);
        }
        // Snapshot on (re)subscribe: the hub sends the current state
        // immediately, and a REST refetch covers any gap.
        void queryClient.invalidateQueries({ queryKey: ["telemetry-job", jobId] });
      } catch {
        // Unauthorized subscriptions surface as the "unauthorized"
        // SignalR state; REST polling continues as the fallback.
      }
    };

    void attach();
    return () => {
      cancelled = true;
      void unsubscribeFromJob(jobId);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [jobId]);

  return {
    telemetry: jobQuery.data as TelemetryJob | undefined,
    timeline: (timelineQuery.data ?? []) as TelemetryEvent[],
    isLoading: jobQuery.isLoading,
    isError: jobQuery.isError,
    signalRState,
    refetch: () => {
      void jobQuery.refetch();
      void timelineQuery.refetch();
    },
  };
}
