export default function ProgressBar({
  value,
  className = "",
}: {
  value: number; // 0..100
  className?: string;
}) {
  const clamped = Math.max(0, Math.min(100, value));
  return (
    <div className={`h-1 w-full overflow-hidden rounded-full bg-cf-surface-raised ${className}`}>
      <div
        className="h-full rounded-full bg-cf-accent-cyan transition-all duration-300"
        style={{ width: `${clamped}%` }}
      />
    </div>
  );
}
