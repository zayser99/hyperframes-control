import type { ProcessStatus } from "../types";

const DOT_CLASS: Record<ProcessStatus, string> = {
  idle: "bg-zinc-600",
  starting: "bg-amber-400 animate-pulse",
  stopping: "bg-amber-400 animate-pulse",
  running: "bg-emerald-400 shadow-[0_0_6px_1px_rgba(52,211,153,0.6)]",
  error: "bg-red-500",
};

export const STATUS_LABEL: Record<ProcessStatus, string> = {
  idle: "Stopped",
  starting: "Starting…",
  stopping: "Stopping…",
  running: "Running",
  error: "Error",
};

export function StatusDot({ status, className = "" }: { status: ProcessStatus; className?: string }) {
  return <span className={`inline-block size-2 shrink-0 rounded-full ${DOT_CLASS[status]} ${className}`} />;
}
