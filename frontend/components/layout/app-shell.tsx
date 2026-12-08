"use client";

import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import { useEffect, useState, type ReactNode } from "react";
import {
  Activity,
  BarChart3,
  Bell,
  Boxes,
  Cpu,
  LayoutDashboard,
  LogOut,
  Play,
  Plus,
  Settings,
  Zap,
} from "lucide-react";

import { apiHealth } from "@/lib/api";
import { useAuthStore } from "@/stores/auth-store";

const NAV = [
  { href: "/", label: "Overview", icon: LayoutDashboard },
  { href: "/jobs", label: "Jobs", icon: Boxes },
  { href: "/jobs/new", label: "New Job", icon: Plus },
  { href: "/workers", label: "Workers", icon: Cpu, soon: true },
  { href: "/benchmarks", label: "Benchmarks", icon: BarChart3, soon: true },
  { href: "/alerts", label: "Alerts", icon: Bell, soon: true },
];

export default function AppShell({ children }: { children: ReactNode }) {
  const pathname = usePathname();
  const router = useRouter();
  const { user, clearSession } = useAuthStore();
  const [apiStatus, setApiStatus] = useState<"ok" | "down" | "checking">("checking");

  useEffect(() => {
    let cancelled = false;
    const check = async () => {
      try {
        await apiHealth();
        if (!cancelled) setApiStatus("ok");
      } catch {
        if (!cancelled) setApiStatus("down");
      }
    };
    void check();
    const id = setInterval(check, 15000);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, []);

  const logout = () => {
    clearSession();
    router.push("/login");
  };

  return (
    <div className="flex min-h-screen bg-cf-bg text-cf-text">
      {/* Sidebar */}
      <aside className="fixed inset-y-0 left-0 flex w-60 flex-col border-r border-cf-border bg-cf-surface">
        <div className="flex h-12 items-center gap-2 border-b border-cf-border px-4">
          <Zap className="h-4 w-4 text-cf-accent-cyan" />
          <span className="text-[15px] font-semibold tracking-tight">ComputeForge</span>
        </div>
        <nav className="flex-1 space-y-0.5 overflow-y-auto px-2 py-3">
          {NAV.map((item) => {
            const active =
              item.href === "/"
                ? pathname === "/"
                : pathname === item.href || pathname.startsWith(`${item.href}/`);
            const Icon = item.icon;
            return (
              <Link
                key={item.href}
                href={item.soon ? "#" : item.href}
                aria-disabled={item.soon}
                onClick={item.soon ? (e) => e.preventDefault() : undefined}
                className={`flex items-center gap-2.5 rounded-md px-2.5 py-1.5 text-[13px] transition-colors ${
                  active
                    ? "bg-cf-surface-raised font-medium text-cf-text"
                    : "text-cf-text-secondary hover:bg-cf-surface-hover hover:text-cf-text"
                } ${item.soon ? "cursor-not-allowed opacity-50" : ""}`}
              >
                <Icon className="h-4 w-4" />
                {item.label}
                {item.soon && (
                  <span className="ml-auto rounded-full bg-cf-surface-raised px-1.5 py-0.5 text-[10px] font-medium text-cf-text-faint">
                    Soon
                  </span>
                )}
              </Link>
            );
          })}
        </nav>
        <div className="border-t border-cf-border px-4 py-3">
          <p className="truncate text-[13px] font-medium">{user?.name ?? user?.email ?? "—"}</p>
          <p className="truncate text-xs text-cf-text-faint">{user?.email}</p>
          <button
            onClick={logout}
            className="mt-2 flex items-center gap-1.5 text-xs text-cf-text-muted hover:text-cf-text"
          >
            <LogOut className="h-3.5 w-3.5" /> Sign out
          </button>
        </div>
      </aside>

      {/* Main column */}
      <div className="ml-60 flex min-h-screen flex-1 flex-col">
        <header className="sticky top-0 z-10 flex h-12 items-center justify-between border-b border-cf-border bg-cf-bg/95 px-6 backdrop-blur">
          <div className="text-[13px] text-cf-text-muted">
            ComputeForge <span className="text-cf-text-faint">/</span>{" "}
            <span className="text-cf-text-secondary">
              {pathname === "/" ? "Overview" : pathname.split("/").filter(Boolean).join(" / ")}
            </span>
          </div>
          <div className="flex items-center gap-2">
            <span
              className={`inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-xs ${
                apiStatus === "ok"
                  ? "border-cf-border bg-cf-surface text-cf-success"
                  : apiStatus === "down"
                    ? "border-cf-border bg-cf-surface text-cf-error"
                    : "border-cf-border bg-cf-surface text-cf-text-muted"
              }`}
            >
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  apiStatus === "ok" ? "bg-cf-success" : apiStatus === "down" ? "bg-cf-error" : "bg-cf-text-muted"
                }`}
              />
              API {apiStatus === "ok" ? "connected" : apiStatus === "down" ? "unreachable" : "checking"}
            </span>
            <Link
              href="/jobs/new"
              className="inline-flex items-center gap-1.5 rounded-md bg-cf-accent px-3 py-1.5 text-[13px] font-medium text-white hover:bg-cf-accent-hover"
            >
              <Play className="h-3.5 w-3.5" /> New Job
            </Link>
          </div>
        </header>

        <main className="flex-1 px-6 py-6">{children}</main>

        <footer className="flex h-8 items-center justify-between border-t border-cf-border px-6 text-xs text-cf-text-faint">
          <span className="flex items-center gap-1.5">
            <Activity className="h-3.5 w-3.5" />
            {apiStatus === "ok" ? "API connected" : apiStatus === "down" ? "API unreachable" : "Checking API…"}
          </span>
          <span className="font-mono">ComputeForge · local development</span>
        </footer>
      </div>
    </div>
  );
}
