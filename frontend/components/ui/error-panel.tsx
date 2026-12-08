import { AlertTriangle } from "lucide-react";

import Button from "./button";

export default function ErrorPanel({
  message,
  onRetry,
}: {
  message: string;
  onRetry?: () => void;
}) {
  return (
    <div className="flex items-start gap-3 rounded-lg border border-cf-error bg-cf-error-bg px-4 py-3">
      <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-cf-error" />
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-cf-text">Something went wrong</p>
        <p className="mt-0.5 break-words text-[13px] text-cf-text-secondary">{message}</p>
        {onRetry && (
          <Button variant="secondary" size="sm" className="mt-2" onClick={onRetry}>
            Retry
          </Button>
        )}
      </div>
    </div>
  );
}
