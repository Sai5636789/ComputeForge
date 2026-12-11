"use client";

import { useMutation, useQuery } from "@tanstack/react-query";
import { useRouter } from "next/navigation";
import { useMemo, useState, type FormEvent } from "react";

import PartitionPreview from "@/components/jobs/partition-preview";
import Button from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import Input from "@/components/ui/input";
import Label from "@/components/ui/label";
import Select from "@/components/ui/select";
import { ApiError, apiFetch } from "@/lib/api";
import type { Algorithm, Job } from "@/types/job";

export default function NewJobPage() {
  const router = useRouter();
  const [name, setName] = useState("monte-carlo-pi");
  const [algorithm, setAlgorithm] = useState("MONTE_CARLO_PI");
  const [samples, setSamples] = useState(1_000_000);
  const [seed, setSeed] = useState(42);
  const [mode, setMode] = useState<"SEQUENTIAL" | "MULTITHREADED" | "DISTRIBUTED">("DISTRIBUTED");
  const [workers, setWorkers] = useState(4);
  const [threads, setThreads] = useState(4);
  const [timeout, setTimeout] = useState(600);
  const [cpuRequest, setCpuRequest] = useState(250);
  const [cpuLimit, setCpuLimit] = useState(500);
  const [memoryRequest, setMemoryRequest] = useState(128);
  const [memoryLimit, setMemoryLimit] = useState(256);
  const [maxRetries, setMaxRetries] = useState(2);
  const [error, setError] = useState("");

  const algorithmsQuery = useQuery({
    queryKey: ["algorithms"],
    queryFn: () => apiFetch<{ algorithms: Algorithm[] }>("/api/v1/algorithms"),
  });
  const algorithms = useMemo(
    () => algorithmsQuery.data?.algorithms ?? [],
    [algorithmsQuery.data],
  );

  const selectedAlgorithm = useMemo(
    () => algorithms.find((a) => a.id === algorithm),
    [algorithms, algorithm],
  );

  const submitMutation = useMutation({
    mutationFn: (payload: Record<string, unknown>) =>
      apiFetch<Job>("/api/v1/jobs", { method: "POST", body: JSON.stringify(payload) }),
    onSuccess: (job) => router.push(`/jobs/${job.id}`),
    onError: (err) => {
      setError(err instanceof ApiError ? err.message : "Failed to submit the job.");
    },
  });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setError("");
    submitMutation.mutate({
      name,
      algorithm,
      parameters: { samples, seed },
      execution: {
        mode,
        workers: mode === "SEQUENTIAL" ? 1 : workers,
        threadsPerWorker: mode === "SEQUENTIAL" ? 1 : threads,
        cpuRequestMillicores: cpuRequest,
        cpuLimitMillicores: cpuLimit,
        memoryRequestMiB: memoryRequest,
        memoryLimitMiB: memoryLimit,
        maxRetries,
        timeoutSeconds: timeout,
      },
    });
  };

  const modeDescription: Record<string, string> = {
    SEQUENTIAL: "One task, one thread. For validation and small runs.",
    MULTITHREADED: "One worker, multiple threads on a single node.",
    DISTRIBUTED: "Tasks spread across workers as Kubernetes Jobs.",
  };

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-semibold">New Job</h1>
        <p className="mt-1 text-[13px] text-cf-text-muted">
          Configure a computational workload. The preview updates live as you edit.
        </p>
      </div>

      <form onSubmit={submit} className="grid items-start gap-4 lg:grid-cols-5">
        {/* Form — 60% */}
        <Card className="lg:col-span-3">
          <CardHeader>
            <CardTitle>Job configuration</CardTitle>
          </CardHeader>
          <CardContent className="space-y-5">
            {error && (
              <p className="rounded-md border border-cf-error bg-cf-error-bg px-3 py-2 text-[13px] text-cf-error">
                {error}
              </p>
            )}
            <div>
              <Label htmlFor="name">Job name</Label>
              <Input
                id="name"
                required
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </div>
            <div>
              <Label htmlFor="algorithm">Algorithm</Label>
              <Select
                id="algorithm"
                value={algorithm}
                onChange={(e) => setAlgorithm(e.target.value)}
              >
                {algorithms.map((a) => (
                  <option key={a.id} value={a.id} disabled={!a.available}>
                    {a.name}
                    {a.available ? "" : " — unavailable"}
                  </option>
                ))}
              </Select>
              {selectedAlgorithm && (
                <p className="mt-1.5 text-xs leading-relaxed text-cf-text-muted">
                  {selectedAlgorithm.description}
                </p>
              )}
            </div>
            <div className="grid grid-cols-2 gap-4">
              <div>
                <Label htmlFor="samples">Samples</Label>
                <Input
                  id="samples"
                  type="number"
                  min={1}
                  max={1_000_000_000}
                  required
                  value={samples}
                  onChange={(e) => setSamples(Number(e.target.value))}
                />
              </div>
              <div>
                <Label htmlFor="seed">Seed</Label>
                <Input
                  id="seed"
                  type="number"
                  required
                  value={seed}
                  onChange={(e) => setSeed(Number(e.target.value))}
                />
              </div>
            </div>
            <div>
              <Label htmlFor="mode">Execution mode</Label>
              <Select
                id="mode"
                value={mode}
                onChange={(e) => setMode(e.target.value as typeof mode)}
              >
                <option value="SEQUENTIAL">Sequential</option>
                <option value="MULTITHREADED">Multithreaded</option>
                <option value="DISTRIBUTED">Distributed</option>
              </Select>
              <p className="mt-1.5 text-xs text-cf-text-muted">{modeDescription[mode]}</p>
            </div>
            {mode !== "SEQUENTIAL" && (
              <div className="grid grid-cols-2 gap-4">
                <div>
                  <Label htmlFor="workers">Workers (1–16)</Label>
                  <Input
                    id="workers"
                    type="number"
                    min={1}
                    max={16}
                    required
                    value={workers}
                    onChange={(e) => setWorkers(Number(e.target.value))}
                  />
                </div>
                <div>
                  <Label htmlFor="threads">Threads per worker (1–16)</Label>
                  <Input
                    id="threads"
                    type="number"
                    min={1}
                    max={16}
                    required
                    value={threads}
                    onChange={(e) => setThreads(Number(e.target.value))}
                  />
                </div>
              </div>
            )}
            <div>
              <Label htmlFor="timeout">Timeout (seconds, 10–3600)</Label>
              <Input
                id="timeout"
                type="number"
                min={10}
                max={3600}
                required
                value={timeout}
                onChange={(e) => setTimeout(Number(e.target.value))}
              />
            </div>
            <div className="grid grid-cols-2 gap-4">
              <div>
                <Label htmlFor="cpuRequest">CPU request (millicores)</Label>
                <Input
                  id="cpuRequest"
                  type="number"
                  min={1}
                  max={8000}
                  required
                  value={cpuRequest}
                  onChange={(e) => setCpuRequest(Number(e.target.value))}
                />
              </div>
              <div>
                <Label htmlFor="cpuLimit">CPU limit (millicores)</Label>
                <Input
                  id="cpuLimit"
                  type="number"
                  min={1}
                  max={16000}
                  required
                  value={cpuLimit}
                  onChange={(e) => setCpuLimit(Number(e.target.value))}
                />
              </div>
              <div>
                <Label htmlFor="memoryRequest">Memory request (MiB)</Label>
                <Input
                  id="memoryRequest"
                  type="number"
                  min={1}
                  max={8192}
                  required
                  value={memoryRequest}
                  onChange={(e) => setMemoryRequest(Number(e.target.value))}
                />
              </div>
              <div>
                <Label htmlFor="memoryLimit">Memory limit (MiB)</Label>
                <Input
                  id="memoryLimit"
                  type="number"
                  min={1}
                  max={16384}
                  required
                  value={memoryLimit}
                  onChange={(e) => setMemoryLimit(Number(e.target.value))}
                />
              </div>
              <div>
                <Label htmlFor="maxRetries">Max retries (0–5)</Label>
                <Input
                  id="maxRetries"
                  type="number"
                  min={0}
                  max={5}
                  required
                  value={maxRetries}
                  onChange={(e) => setMaxRetries(Number(e.target.value))}
                />
              </div>
            </div>
            <div className="flex gap-2 pt-1">
              <Button type="submit" disabled={submitMutation.isPending}>
                {submitMutation.isPending ? "Submitting…" : "Submit Job"}
              </Button>
              <Button type="button" variant="secondary" onClick={() => router.push("/jobs")}>
                Cancel
              </Button>
            </div>
          </CardContent>
        </Card>

        {/* Live preview — 40% */}
        <Card className="lg:col-span-2">
          <CardHeader>
            <CardTitle>Live preview</CardTitle>
          </CardHeader>
          <CardContent className="space-y-5">
            <div>
              <p className="mb-2 text-[13px] font-medium text-cf-text">Task partition</p>
              <PartitionPreview
                samples={samples}
                workers={mode === "SEQUENTIAL" ? 1 : workers}
                seed={seed}
                mode={mode}
              />
            </div>
            <div className="border-t border-cf-border pt-4">
              <p className="mb-2 text-[13px] font-medium text-cf-text">Resource summary</p>
              <dl className="space-y-1.5 text-[13px]">
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">Workers</dt>
                  <dd className="tnum font-mono">{mode === "SEQUENTIAL" ? 1 : workers}</dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">Threads per worker</dt>
                  <dd className="tnum font-mono">{mode === "SEQUENTIAL" ? 1 : threads}</dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">Total threads</dt>
                  <dd className="tnum font-mono">
                    {(mode === "SEQUENTIAL" ? 1 : workers) * (mode === "SEQUENTIAL" ? 1 : threads)}
                  </dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">CPU per worker</dt>
                  <dd className="tnum font-mono">
                    {cpuRequest}–{cpuLimit}m
                  </dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">Memory per worker</dt>
                  <dd className="tnum font-mono">
                    {memoryRequest}–{memoryLimit} MiB
                  </dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">Max retries</dt>
                  <dd className="tnum font-mono">{maxRetries}</dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">Timeout</dt>
                  <dd className="tnum font-mono">{timeout}s</dd>
                </div>
                <div className="flex justify-between">
                  <dt className="text-cf-text-muted">Algorithm</dt>
                  <dd className="font-mono">{algorithm}</dd>
                </div>
              </dl>
            </div>
          </CardContent>
        </Card>
      </form>
    </div>
  );
}
