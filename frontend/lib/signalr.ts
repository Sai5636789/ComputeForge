// SignalR client for live telemetry. One shared connection for the
// whole app; job pages subscribe/unsubscribe to their job's group.
//
// Auth: the Django JWT travels in the Authorization: Bearer header
// only (repo rule — never in query parameters). The browser
// WebSocket handshake cannot carry that header, and the SignalR
// Server-Sent Events transport is EventSource-based, which also
// cannot send headers (the client would put the token in the URL).
// So the connection uses LongPolling only: its XHR/fetch requests
// carry the Authorization header. Reconnection is automatic; on
// reconnect the caller re-subscribes and the REST endpoints provide
// full state recovery.

import {
  HttpTransportType,
  HubConnection,
  HubConnectionBuilder,
  HubConnectionState,
  LogLevel,
} from "@microsoft/signalr";
import { create } from "zustand";

import { useAuthStore } from "@/stores/auth-store";
import { TELEMETRY_URL } from "@/lib/telemetry";

export type SignalRState =
  | "disconnected"
  | "connecting"
  | "connected"
  | "reconnecting"
  | "unauthorized"
  | "failed";

interface SignalRStoreState {
  state: SignalRState;
  lastError: string | null;
  setState: (state: SignalRState, error?: string | null) => void;
}

export const useSignalRStore = create<SignalRStoreState>()((set) => ({
  state: "disconnected",
  lastError: null,
  setState: (state, error = null) => set({ state, lastError: error }),
}));

let connection: HubConnection | null = null;
const subscribedJobs = new Set<string>();

function buildConnection(): HubConnection {
  const conn = new HubConnectionBuilder()
    .withUrl(`${TELEMETRY_URL}/hubs/telemetry`, {
      // LongPolling only: its XHR/fetch requests carry the
      // Authorization header. WebSockets cannot carry it on the
      // handshake, and the SSE transport is EventSource-based, which
      // also cannot send headers (the client would put the token in
      // the URL) — both are deliberately excluded.
      transport: HttpTransportType.LongPolling,
      accessTokenFactory: () => useAuthStore.getState().access ?? "",
    })
    .withAutomaticReconnect([0, 2000, 5000, 10000, 30000])
    .configureLogging(LogLevel.Warning)
    .build();

  conn.onreconnecting(() => useSignalRStore.getState().setState("reconnecting"));
  conn.onreconnected(async () => {
    useSignalRStore.getState().setState("connected");
    // Subscription recovery: re-join every job group.
    for (const jobId of subscribedJobs) {
      try {
        await conn.invoke("SubscribeToJob", jobId);
      } catch {
        // The job page's hook re-subscribes on the next render cycle;
        // a single failed re-join must not break the connection.
      }
    }
  });
  conn.onclose((error) => {
    const message = error?.message ?? "";
    useSignalRStore.getState().setState(
      /401|unauthorized/i.test(message) ? "unauthorized" : "failed",
      message || null,
    );
  });

  return conn;
}

export async function ensureSignalRConnection(): Promise<HubConnection> {
  if (connection && connection.state === HubConnectionState.Connected) {
    return connection;
  }
  if (connection && connection.state === HubConnectionState.Connecting) {
    return connection;
  }
  if (!connection) {
    connection = buildConnection();
  }
  useSignalRStore.getState().setState("connecting");
  try {
    await connection.start();
    useSignalRStore.getState().setState("connected");
  } catch (error) {
    const message = error instanceof Error ? error.message : "Connection failed.";
    useSignalRStore.getState().setState(
      /401|unauthorized/i.test(message) ? "unauthorized" : "failed",
      message,
    );
    throw error;
  }
  return connection;
}

export async function subscribeToJob(jobId: string): Promise<void> {
  const conn = await ensureSignalRConnection();
  await conn.invoke("SubscribeToJob", jobId);
  subscribedJobs.add(jobId);
}

export async function unsubscribeFromJob(jobId: string): Promise<void> {
  subscribedJobs.delete(jobId);
  if (connection && connection.state === HubConnectionState.Connected) {
    try {
      await connection.invoke("UnsubscribeFromJob", jobId);
    } catch {
      // Connection is going away anyway; ignore.
    }
  }
}

export function getSignalRConnection(): HubConnection | null {
  return connection;
}
