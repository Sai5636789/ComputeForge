import { Zap } from "lucide-react";
import type { ReactNode } from "react";

export default function AuthLayout({ children }: { children: ReactNode }) {
  return (
    <div className="flex min-h-screen flex-col items-center justify-center bg-cf-bg px-4">
      <div className="mb-8 flex items-center gap-2">
        <Zap className="h-5 w-5 text-cf-accent-cyan" />
        <span className="text-lg font-semibold tracking-tight">ComputeForge</span>
      </div>
      <div className="w-full max-w-sm rounded-lg border border-cf-border bg-cf-surface p-6">
        {children}
      </div>
      <p className="mt-6 text-xs text-cf-text-faint">
        Kubernetes-native distributed computing · local development
      </p>
    </div>
  );
}
