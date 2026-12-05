import { useEffect } from "react";
import { ExternalLink, Ghost, Loader2, RefreshCw, Skull, X } from "lucide-react";
import { api } from "../services/tauri";
import { toastError } from "../hooks/useToasts";
import type { UseOrphans } from "../hooks/useOrphans";
import type { OrphanProcess, OrphanRole, ProjectView } from "../types";

interface OrphanPanelProps {
  open: boolean;
  onClose: () => void;
  orphans: UseOrphans;
  projects: ProjectView[];
}

const ROLE_STYLE: Record<OrphanRole, { label: string; className: string }> = {
  preview: { label: "preview", className: "bg-emerald-950/60 text-emerald-300 border-emerald-900" },
  check: { label: "check", className: "bg-sky-950/60 text-sky-300 border-sky-900" },
  render: { label: "render", className: "bg-violet-950/60 text-violet-300 border-violet-900" },
  warmCheck: { label: "warm check", className: "bg-zinc-900 text-zinc-400 border-zinc-700" },
  helper: { label: "helper", className: "bg-zinc-900 text-zinc-400 border-zinc-700" },
  browser: { label: "chrome", className: "bg-amber-950/50 text-amber-300 border-amber-900" },
  other: { label: "hyperframes", className: "bg-zinc-900 text-zinc-300 border-zinc-700" },
};

function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(0)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(1)} GB`;
}

function formatAge(startTimeSecs: number): string {
  const seconds = Math.max(0, Math.floor(Date.now() / 1000 - startTimeSecs));
  if (seconds < 60) return `${seconds}s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`;
  return `${Math.floor(seconds / 86400)}d`;
}

export function OrphanPanel({ open, onClose, orphans, projects }: OrphanPanelProps) {
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const active = orphans.orphans.filter((o) => !o.autoExits);
  const helpers = orphans.orphans.filter((o) => o.autoExits);
  const projectName = (id: string | null) => projects.find((p) => p.id === id)?.name ?? null;

  return (
    <div className="fixed inset-0 z-30 flex justify-end bg-black/40" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <aside className="flex h-full w-[30rem] max-w-full flex-col border-l border-zinc-800 bg-zinc-900 shadow-2xl">
        <header className="flex items-center gap-2 border-b border-zinc-800 px-4 py-3">
          <Ghost className="size-4 text-amber-400" />
          <h2 className="text-sm font-semibold text-zinc-100">Orphan processes</h2>
          <span className="text-xs text-zinc-500">not started by this app</span>
          <button
            type="button"
            onClick={onClose}
            className="ml-auto rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
          >
            <X className="size-4" />
          </button>
        </header>

        <div className="min-h-0 flex-1 space-y-5 overflow-y-auto p-4">
          {orphans.orphans.length === 0 ? (
            <div className="pt-10 text-center">
              <p className="text-sm text-zinc-300">No unmanaged HyperFrames processes.</p>
              <p className="mt-1 text-xs text-zinc-500">
                Previews or renders started by agents or other terminals will show up here.
              </p>
            </div>
          ) : (
            <>
              <OrphanSection
                title="Orphans"
                hint="Keep running until killed; previews hold their port."
                items={active}
                orphans={orphans}
                projectName={projectName}
              />
              <OrphanSection
                title="Helpers"
                hint="Started by the CLI to speed up later runs; they exit on their own when idle."
                items={helpers}
                orphans={orphans}
                projectName={projectName}
              />
            </>
          )}
        </div>

        <footer className="flex items-center gap-2 border-t border-zinc-800 px-4 py-3">
          <button
            type="button"
            onClick={() => void orphans.scan()}
            disabled={orphans.scanning}
            className="inline-flex items-center gap-1.5 rounded-md border border-zinc-700 px-3 py-1.5 text-sm text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-50"
          >
            <RefreshCw className={`size-4 ${orphans.scanning ? "animate-spin" : ""}`} /> Refresh
          </button>
          <span className="text-[11px] text-zinc-500">
            {orphans.lastScanAt
              ? `Scanned ${new Date(orphans.lastScanAt).toLocaleTimeString(undefined, { hour12: false })} · every 10s`
              : "Scanning…"}
          </span>
          <button
            type="button"
            onClick={() => void orphans.killAll()}
            disabled={orphans.orphans.length === 0 || orphans.killingPids.size > 0}
            className="ml-auto inline-flex items-center gap-1.5 rounded-md bg-red-600/90 px-3 py-1.5 text-sm font-medium text-white transition hover:bg-red-500 disabled:cursor-not-allowed disabled:opacity-40"
          >
            <Skull className="size-4" /> Kill All Orphans
          </button>
        </footer>
      </aside>
    </div>
  );
}

function OrphanSection({
  title,
  hint,
  items,
  orphans,
  projectName,
}: {
  title: string;
  hint: string;
  items: OrphanProcess[];
  orphans: UseOrphans;
  projectName: (id: string | null) => string | null;
}) {
  if (items.length === 0) return null;
  return (
    <section className="space-y-2">
      <div>
        <h3 className="text-[11px] font-medium tracking-wider text-zinc-500 uppercase">
          {title} <span className="text-zinc-600">({items.length})</span>
        </h3>
        <p className="text-[11px] text-zinc-600">{hint}</p>
      </div>
      <ul className="space-y-2">
        {items.map((orphan) => (
          <OrphanItem
            key={`${orphan.pid}:${orphan.startTime}`}
            orphan={orphan}
            killing={orphans.killingPids.has(orphan.pid)}
            onKill={() => void orphans.kill(orphan)}
            projectName={projectName(orphan.projectId)}
          />
        ))}
      </ul>
    </section>
  );
}

function OrphanItem({
  orphan,
  killing,
  onKill,
  projectName,
}: {
  orphan: OrphanProcess;
  killing: boolean;
  onKill: () => void;
  projectName: string | null;
}) {
  const role = ROLE_STYLE[orphan.role];
  const openUrl = async () => {
    if (!orphan.url) return;
    try {
      await api.openPreviewUrl(orphan.url);
    } catch (error) {
      toastError("Could not open the browser", error);
    }
  };

  return (
    <li className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
      <div className="flex items-center gap-2">
        <span className={`rounded border px-1.5 py-0.5 text-[10px] font-medium uppercase ${role.className}`}>
          {role.label}
        </span>
        <span className="font-mono text-xs text-zinc-300">PID {orphan.pid}</span>
        <span className="text-[11px] text-zinc-500">
          {orphan.processCount} proc · {formatBytes(orphan.memoryBytes)} · up {formatAge(orphan.startTime)}
        </span>
        <button
          type="button"
          onClick={onKill}
          disabled={killing}
          className="ml-auto inline-flex items-center gap-1 rounded-md border border-red-900/70 px-2 py-1 text-xs text-red-300 transition hover:bg-red-950/60 disabled:opacity-50"
        >
          {killing ? <Loader2 className="size-3.5 animate-spin" /> : <Skull className="size-3.5" />}
          Kill
        </button>
      </div>
      <p className="selectable mt-2 truncate font-mono text-[11px] text-zinc-400" title={orphan.command}>
        {orphan.command}
      </p>
      {(orphan.cwd || orphan.url) && (
        <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px]">
          {orphan.cwd && (
            <span className="selectable min-w-0 truncate text-zinc-500" title={orphan.cwd}>
              {projectName ? <span className="text-zinc-300">{projectName} · </span> : null}
              {orphan.cwd}
            </span>
          )}
          {orphan.url && (
            <button
              type="button"
              onClick={() => void openUrl()}
              className="inline-flex items-center gap-1 font-mono text-emerald-400 hover:text-emerald-300"
            >
              <ExternalLink className="size-3" /> :{orphan.port}
            </button>
          )}
        </div>
      )}
    </li>
  );
}
