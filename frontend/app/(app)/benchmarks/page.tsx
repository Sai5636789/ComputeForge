"use client";

import {
  Bar,
  BarChart,
  CartesianGrid,
  Legend,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

// Measured numbers only — from docs/compute-engine.md (native build,
// `-O3 -march=native`, medians of 5 trials at 1M/10M/50M and 3 trials
// at 1B, seed 42, on this VM). Nothing here is estimated or projected.
// Multithreaded medians on this VM are NOT reproducible (shared
// ~1.5-CPU cell); the Mac re-measurement is the one that counts.
const NATIVE = [
  { samples: "1M", sequential: 1, threads4: 2, speedup: "0.50x" },
  { samples: "10M", sequential: 7, threads4: 4, speedup: "1.75x" },
  { samples: "50M", sequential: 37, threads4: 53, speedup: "0.70x" },
  { samples: "1B", sequential: 739, threads4: 616, speedup: "1.20x" },
];

const PORTABLE = [
  { samples: "10M", sequential: 43, threads4: 9, speedup: "4.78x" },
  { samples: "50M", sequential: 184, threads4: 140, speedup: "1.31x" },
  { samples: "1B", sequential: 3589, threads4: 2939, speedup: "1.22x" },
];

function BenchmarkTable({
  rows,
  title,
  note,
}: {
  rows: typeof NATIVE;
  title: string;
  note: string;
}) {
  return (
    <Card>
      <CardHeader>
        <CardTitle>{title}</CardTitle>
      </CardHeader>
      <CardContent>
        <table className="w-full text-[13px]">
          <thead>
            <tr className="border-b border-cf-border text-left text-xs text-cf-text-muted">
              <th className="py-2 pr-2 font-medium">Samples</th>
              <th className="py-2 pr-2 text-right font-medium">Sequential</th>
              <th className="py-2 pr-2 text-right font-medium">4 threads</th>
              <th className="py-2 text-right font-medium">Speedup</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.samples} className="border-b border-cf-border last:border-0">
                <td className="py-2 pr-2 font-mono">{row.samples}</td>
                <td className="tnum py-2 pr-2 text-right font-mono">{row.sequential} ms</td>
                <td className="tnum py-2 pr-2 text-right font-mono">{row.threads4} ms</td>
                <td className="tnum py-2 text-right font-mono">{row.speedup}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="mt-3 text-xs text-cf-text-faint">{note}</p>
      </CardContent>
    </Card>
  );
}

export default function BenchmarksPage() {
  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-semibold">Benchmarks</h1>
        <p className="mt-1 text-[13px] text-cf-text-muted">
          Measured Monte Carlo Pi compute times from the C++ worker — local runs only.
          No distributed end-to-end comparison exists yet: that needs a live cluster,
          and at 1M–50M samples the compute finishes in milliseconds, so orchestration
          (pod startup, seconds) would dominate it.
        </p>
      </div>

      <Card>
        <CardHeader>
          <CardTitle>Native build — sequential vs 4 threads (ms)</CardTitle>
        </CardHeader>
        <CardContent>
          <div className="h-64 w-full">
            <ResponsiveContainer width="100%" height="100%">
              <BarChart data={NATIVE} margin={{ top: 4, right: 8, bottom: 4, left: 8 }}>
                <CartesianGrid stroke="#2c3235" strokeDasharray="3 3" vertical={false} />
                <XAxis dataKey="samples" tick={{ fill: "#a1a1aa", fontSize: 12 }} />
                <YAxis tick={{ fill: "#a1a1aa", fontSize: 12 }} />
                <Tooltip
                  contentStyle={{
                    backgroundColor: "#181b1f",
                    border: "1px solid #2c3235",
                    borderRadius: 8,
                    fontSize: 12,
                  }}
                  labelStyle={{ color: "#ededed" }}
                />
                <Legend wrapperStyle={{ fontSize: 12 }} />
                <Bar dataKey="sequential" name="Sequential" fill="#5794f2" />
                <Bar dataKey="threads4" name="4 threads" fill="#22d3ee" />
              </BarChart>
            </ResponsiveContainer>
          </div>
          <p className="mt-3 text-xs text-cf-text-faint">
            Medians, native build (`-O3 -march=native`), seed 42. The 1B bar dominates the
            scale — the table below gives the exact values.
          </p>
        </CardContent>
      </Card>

      <BenchmarkTable
        rows={NATIVE}
        title="Native build (-O3 -march=native)"
        note="Medians of 5 trials (1M/10M/50M) and 3 trials (1B). The -march=native flag alone is worth ~5x on the hot loop (1B sequential: ~3.5 s portable vs ~0.74 s native). Pi absolute error < 0.0025 at 1M, < 0.00005 at 1B."
      />
      <BenchmarkTable
        rows={PORTABLE}
        title="Portable build (-O3, no -march=native)"
        note="Same worker, same method. Portable numbers exist so the flag's effect is visible; the native build is the default."
      />

      <Card>
        <CardHeader>
          <CardTitle>What these numbers do not show</CardTitle>
        </CardHeader>
        <CardContent className="space-y-2 text-[13px] text-cf-text-muted">
          <p>
            Multithreaded medians are <strong className="text-cf-text">not reproducible on this VM</strong>:
            the 50M 4-thread trials ranged 15–75 ms and the median flipped between 0.70x
            and 1.31x across runs. This VM is a shared ~1.5-CPU cell, so four OpenMP
            threads contend for ~1.5 cores. The only stable multithreaded signal is at
            1B samples, where both builds agree on ~1.2x — just under the 1.5x ceiling
            the cell allows.
          </p>
          <p>
            The Mac measurement (8 performance cores) is the one that counts and belongs
            to the final benchmarking pass. To reproduce these numbers locally, run{" "}
            <span className="font-mono text-cf-text-secondary">benchmarks/monte-carlo-local.sh</span>;
            raw RESULT records live in{" "}
            <span className="font-mono text-cf-text-secondary">benchmarks/monte-carlo-local-results.ndjson</span>.
          </p>
        </CardContent>
      </Card>
    </div>
  );
}
