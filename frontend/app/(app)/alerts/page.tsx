"use client";

import { useQuery } from "@tanstack/react-query";
import Link from "next/link";
import { useState } from "react";

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import ErrorPanel from "@/components/ui/error-panel";
import Skeleton from "@/components/ui/skeleton";
import { getTelemetryAlerts } from "@/lib/telemetry";
import type { TelemetryAlert } from "@/types/telemetry";

const FILTERS = ["all", "error", "warning", "info"] as const;

export default function AlertsPage() {
  const [filter, setFilter] = useState<(typeof FILTERS)[number]>("all");
  const alertsQuery = useQuery({
    queryKey: ["telemetry-alerts"],
    queryFn: () => getTelemetryAlerts(),
    refetchInterval: 15000,
    retry: false,
  });

  const all = alertsQuery.data ?? [];
  const alerts = filter === "all" ? all : all.filter((a) => a.severity === filter);

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-semibold">Alerts</h1>
        <p className="mt-1 text-[13px] text-cf-text-muted">
          Real alerts from job and task failures, timeouts, retry exhaustion, and
          prolonged pending — deduplicated per episode. Generated only from real
          events; nothing here is fabricated.
        </p>
      </div>

      <div className="flex gap-2">
        {FILTERS.map((f) => (
          <button
            key={f}
            onClick={() => setFilter(f)}
            className={`rounded-md border px-3 py-1.5 text-[13px] capitalize transition-colors ${
              filter === f
                ? "border-cf-accent bg-cf-accent text-white"
                : "border-cf-border bg-cf-surface text-cf-text-secondary hover:bg-cf-surface-hover"
            }`}
          >
            {f}
            {f !== "all" && (
              <span className="ml-1.5 font-mono text-xs">
                {all.filter((a) => a.severity === f).length}
              </span>
            )}
          </button>
        ))}
      </div>

      <Card>
        <CardHeader>
          <CardTitle>
            {alerts.length} alert{alerts.length === 1 ? "" : "s"}
          </CardTitle>
        </CardHeader>
        {alertsQuery.isLoading ? (
          <div className="space-y-2 px-4 py-4">
            <Skeleton className="h-9 w-full" />
            <Skeleton className="h-9 w-full" />
          </div>
        ) : alertsQuery.isError ? (
          <CardContent>
            <ErrorPanel
              message="Could not load alerts. The telemetry service may be unreachable."
              onRetry={() => void alertsQuery.refetch()}
            />
          </CardContent>
        ) : alerts.length === 0 ? (
          <p className="px-4 py-6 text-[13px] text-cf-text-muted">
            {all.length === 0
              ? "No alerts. Failures, timeouts, and stalled jobs will appear here."
              : `No ${filter} alerts.`}
          </p>
        ) : (
          <div className="divide-y divide-cf-border">
            {alerts.map((alert: TelemetryAlert) => (
              <Link
                key={alert.id}
                href={`/jobs/${alert.jobId}`}
                className="block px-4 py-3 hover:bg-cf-surface-hover"
              >
                <div className="flex flex-wrap items-center gap-2 text-[13px]">
                  <span
                    className={`rounded-full px-2 py-0.5 text-xs font-medium ${
                      alert.severity === "error"
                        ? "bg-cf-error-bg text-cf-error"
                        : alert.severity === "warning"
                          ? "bg-cf-warning-bg text-cf-warning"
                          : "bg-cf-surface-raised text-cf-text-muted"
                    }`}
                  >
                    {alert.severity}
                  </span>
                  <span className="font-medium">{alert.type}</span>
                  <span className="font-mono text-xs text-cf-text-faint">
                    {new Date(alert.createdAt).toLocaleString()}
                  </span>
                </div>
                <p className="mt-1 text-[13px] text-cf-text-muted">{alert.message}</p>
                <p className="mt-1 font-mono text-xs text-cf-text-faint">{alert.jobId}</p>
              </Link>
            ))}
          </div>
        )}
      </Card>
    </div>
  );
}
