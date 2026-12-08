"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState, type FormEvent } from "react";

import Button from "@/components/ui/button";
import Input from "@/components/ui/input";
import Label from "@/components/ui/label";
import { ApiError, apiFetch } from "@/lib/api";
import { useAuthStore } from "@/stores/auth-store";
import type { User } from "@/types/job";

export default function LoginPage() {
  const router = useRouter();
  const setSession = useAuthStore((s) => s.setSession);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    setPending(true);
    try {
      const data = await apiFetch<{ user: User; access: string; refresh: string }>(
        "/api/v1/auth/login",
        { method: "POST", body: JSON.stringify({ email, password }) },
      );
      setSession(data.user, data.access, data.refresh);
      router.push("/");
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Login failed. Please try again.");
    } finally {
      setPending(false);
    }
  };

  return (
    <form onSubmit={submit}>
      <h1 className="text-xl font-semibold">Log in</h1>
      <p className="mt-1 text-[13px] text-cf-text-muted">
        Sign in to your ComputeForge account.
      </p>
      {error && (
        <p className="mt-4 rounded-md border border-cf-error bg-cf-error-bg px-3 py-2 text-[13px] text-cf-error">
          {error}
        </p>
      )}
      <div className="mt-5 space-y-4">
        <div>
          <Label htmlFor="email">Email</Label>
          <Input
            id="email"
            type="email"
            autoComplete="email"
            required
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            placeholder="you@example.com"
          />
        </div>
        <div>
          <Label htmlFor="password">Password</Label>
          <Input
            id="password"
            type="password"
            autoComplete="current-password"
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder="••••••••"
          />
        </div>
        <Button type="submit" className="w-full" disabled={pending}>
          {pending ? "Signing in…" : "Log in"}
        </Button>
      </div>
      <p className="mt-4 text-center text-[13px] text-cf-text-muted">
        No account yet?{" "}
        <Link href="/register" className="text-cf-accent hover:underline">
          Register
        </Link>
      </p>
    </form>
  );
}
