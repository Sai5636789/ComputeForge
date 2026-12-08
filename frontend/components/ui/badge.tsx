import type { ReactNode } from "react";

type Tone = "success" | "running" | "queued" | "warning" | "error" | "neutral" | "accent";

const tones: Record<Tone, string> = {
  success: "bg-cf-success-bg text-cf-success",
  running: "bg-cf-running-bg text-cf-running",
  queued: "bg-cf-surface-raised text-cf-queued",
  warning: "bg-cf-warning-bg text-cf-warning",
  error: "bg-cf-error-bg text-cf-error",
  neutral: "bg-cf-surface-raised text-cf-text-secondary",
  accent: "bg-cf-accent-soft text-cf-accent",
};

export default function Badge({
  tone = "neutral",
  children,
  className = "",
}: {
  tone?: Tone;
  children: ReactNode;
  className?: string;
}) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium ${tones[tone]} ${className}`}
    >
      {children}
    </span>
  );
}
