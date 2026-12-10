import { useAuthStore } from "@/stores/auth-store";

const API_URL = process.env.NEXT_PUBLIC_API_URL ?? "http://127.0.0.1:8000";

export class ApiError extends Error {
  status: number;
  code: string;
  details: unknown;

  constructor(status: number, code: string, message: string, details: unknown = {}) {
    super(message);
    this.status = status;
    this.code = code;
    this.details = details;
  }
}

async function refreshAccess(): Promise<string | null> {
  const { refresh, setSession, clearSession, user } = useAuthStore.getState();
  if (!refresh || !user) return null;
  try {
    const res = await fetch(`${API_URL}/api/v1/auth/refresh`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ refresh }),
    });
    if (!res.ok) {
      clearSession();
      return null;
    }
    const data = await res.json();
    setSession(user, data.access, data.refresh ?? refresh);
    return data.access as string;
  } catch {
    clearSession();
    return null;
  }
}

export async function apiFetch<T>(
  path: string,
  init: RequestInit = {},
  base: string = API_URL,
): Promise<T> {
  const doFetch = async (token: string | null) => {
    const headers: Record<string, string> = {
      "Content-Type": "application/json",
      ...((init.headers as Record<string, string> | undefined) ?? {}),
    };
    if (token) headers["Authorization"] = `Bearer ${token}`;
    return fetch(`${base}${path}`, { ...init, headers });
  };

  let token = useAuthStore.getState().access;
  let res = await doFetch(token);
  if (res.status === 401 && token) {
    token = await refreshAccess();
    if (token) res = await doFetch(token);
  }
  if (res.status === 401) {
    useAuthStore.getState().clearSession();
    throw new ApiError(401, "unauthenticated", "Your session has expired. Please log in again.");
  }
  const text = await res.text();
  const data = text ? (JSON.parse(text) as Record<string, unknown>) : {};
  if (!res.ok) {
    const err = (data["error"] as Record<string, unknown> | undefined) ?? {};
    throw new ApiError(
      res.status,
      (err["code"] as string | undefined) ?? "error",
      (err["message"] as string | undefined) ?? `Request failed (${res.status}).`,
      err["details"] ?? {},
    );
  }
  return data as T;
}

export async function apiHealth(): Promise<{ status: string; checks: Record<string, string> }> {
  const res = await fetch(`${API_URL}/health`);
  const data = (await res.json()) as { status: string; checks: Record<string, string> };
  if (!res.ok) throw new Error("API health check failed");
  return data;
}
