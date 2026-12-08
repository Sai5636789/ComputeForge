"use client";

import { useRouter } from "next/navigation";
import { useEffect, useState, type ReactNode } from "react";

import AppShell from "@/components/layout/app-shell";
import { useAuthStore } from "@/stores/auth-store";

export default function AppLayout({ children }: { children: ReactNode }) {
  const router = useRouter();
  const access = useAuthStore((s) => s.access);
  // Zustand persist rehydrates from localStorage, but during SSR
  // hydration the selector still returns the server snapshot
  // (access === null) on the first render. Do not redirect until
  // hydration is confirmed finished, otherwise every full page load
  // bounces an authenticated user to /login.
  const [hydrated, setHydrated] = useState(false);

  useEffect(() => {
    const unsub = useAuthStore.persist.onFinishHydration(() => setHydrated(true));
    if (useAuthStore.persist.hasHydrated()) setHydrated(true);
    return unsub;
  }, []);

  useEffect(() => {
    if (hydrated && !access) router.replace("/login");
  }, [hydrated, access, router]);

  if (!hydrated || !access) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-cf-bg text-sm text-cf-text-muted">
        Loading…
      </div>
    );
  }

  return <AppShell>{children}</AppShell>;
}
