import { useState } from "react";
import {
  Check,
  CheckCircle2,
  Copy,
  ExternalLink,
  Film,
  FolderOpen,
  Loader2,
  MinusCircle,
  Play,
  RotateCw,
  ShieldCheck,
  Square,
  X,
  XCircle,
} from "lucide-react";
import { api, copyToClipboard } from "../services/tauri";
import { toastError } from "../hooks/useToasts";
import type { ProjectProcesses } from "../hooks/useProcessEvents";
import type { ProcessSnapshot, ProjectView, RenderFormat, RenderOptions, RenderQuality, RunOutcome } from "../types";
import { STATUS_LABEL, StatusDot } from "./StatusDot";

interface ControlBarProps {
  project: ProjectView;
  processes: ProjectProcesses;
}

export function ControlBar({ project, processes }: ControlBarProps) {
  return (
    <div className="space-y-3 border-b border-zinc-800/80 px-6 py-3">
      <PreviewControls project={project} snapshot={processes.preview} />
      <div className="flex flex-wrap items-start gap-x-8 gap-y-3">
        <CheckControls project={project} snapshot={processes.check} />
        <RenderControls project={project} snapshot={processes.render} />
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds.toFixed(1)} s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes}m ${String(Math.round(seconds % 60)).padStart(2, "0")}s`;
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

function useAction() {
  const [pending, setPending] = useState<string | null>(null);
  const run = async (name: string, label: string, action: () => Promise<unknown>) => {
    setPending(name);
    try {
      await action();
    } catch (error) {
      toastError(`Could not ${label}`, error);
    } finally {
      setPending(null);
    }
  };
  return { pending, run };
}

const buttonBase =
  "inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 text-sm font-medium transition disabled:cursor-not-allowed disabled:opacity-40";
const secondaryButton = `${buttonBase} border border-zinc-800 text-zinc-300 hover:bg-zinc-800`;

// ---------------------------------------------------------------------------
// Preview
// ---------------------------------------------------------------------------

function PreviewControls({ project, snapshot }: { project: ProjectView; snapshot?: ProcessSnapshot }) {
  const status = snapshot?.status ?? "idle";
  const { pending, run } = useAction();
  const [copied, setCopied] = useState(false);
  const busy = pending !== null;
  const canStart = (status === "idle" || status === "error") && project.exists;
  const canStop = status === "starting" || status === "running";

  const copyUrl = async (url: string) => {
    try {
      await copyToClipboard(url);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      toastError("Could not copy URL", error);
    }
  };

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        {status === "idle" || status === "error" ? (
          <button
            type="button"
            onClick={() => void run("start", "start preview", () => api.startPreview(project.id))}
            disabled={!canStart || busy}
            className={`${buttonBase} bg-emerald-600 text-white hover:bg-emerald-500`}
          >
            {pending === "start" ? <Loader2 className="size-4 animate-spin" /> : <Play className="size-4" />}
            Start Preview
          </button>
        ) : (
          <button
            type="button"
            onClick={() => void run("stop", "stop preview", () => api.stopProcess(project.id, "preview"))}
            disabled={!canStop || busy}
            className={`${buttonBase} bg-zinc-800 text-zinc-100 hover:bg-red-600/80`}
          >
            {pending === "stop" || status === "stopping" ? (
              <Loader2 className="size-4 animate-spin" />
            ) : (
              <Square className="size-3.5 fill-current" />
            )}
            Stop Preview
          </button>
        )}

        <button
          type="button"
          onClick={() => void run("restart", "restart preview", () => api.restartPreview(project.id))}
          disabled={status !== "running" || busy}
          title="Restart preview"
          className={secondaryButton}
        >
          <RotateCw className={`size-4 ${pending === "restart" ? "animate-spin" : ""}`} />
          Restart
        </button>

        <div className="ml-1 flex items-center gap-2 text-xs text-zinc-400">
          <StatusDot status={status} />
          <span>Preview: {STATUS_LABEL[status]}</span>
          {snapshot?.pid != null && <span className="font-mono text-zinc-600">PID {snapshot.pid}</span>}
        </div>

        {snapshot?.url && (
          <div className="ml-auto flex items-center gap-1 rounded-md border border-zinc-800 bg-zinc-950 py-0.5 pr-0.5 pl-2.5">
            <span className="selectable max-w-80 truncate font-mono text-xs text-emerald-300" title={snapshot.url}>
              {snapshot.url}
            </span>
            <button
              type="button"
              onClick={() => void copyUrl(snapshot.url!)}
              title="Copy URL"
              className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
            >
              {copied ? <Check className="size-3.5 text-emerald-400" /> : <Copy className="size-3.5" />}
            </button>
            <button
              type="button"
              onClick={() => void run("open", "open the browser", () => api.openPreviewUrl(snapshot.url!))}
              className="inline-flex items-center gap-1 rounded bg-zinc-800 px-2 py-1 text-xs text-zinc-100 transition hover:bg-zinc-700"
            >
              <ExternalLink className="size-3.5" /> Open in Browser
            </button>
          </div>
        )}
      </div>

      {status === "error" && snapshot?.message && (
        <p className="selectable text-xs break-words text-red-400">{snapshot.message}</p>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Check
// ---------------------------------------------------------------------------

function OutcomeBadge({ outcome, labels }: { outcome: RunOutcome; labels: Record<RunOutcome["result"], string> }) {
  const styles = {
    success: { icon: CheckCircle2, className: "border-emerald-800/70 bg-emerald-950/40 text-emerald-300" },
    failure: { icon: XCircle, className: "border-red-900/70 bg-red-950/40 text-red-300" },
    cancelled: { icon: MinusCircle, className: "border-zinc-700 bg-zinc-900 text-zinc-400" },
  }[outcome.result];
  const Icon = styles.icon;
  const finished = new Date(outcome.finishedAt).toLocaleTimeString(undefined, { hour12: false });
  return (
    <span
      title={`Finished at ${finished}${outcome.exitCode != null ? ` · exit code ${outcome.exitCode}` : ""}`}
      className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs ${styles.className}`}
    >
      <Icon className="size-3.5" />
      {labels[outcome.result]}
      <span className="opacity-60">· {formatDuration(outcome.durationMs)}</span>
    </span>
  );
}

function CheckControls({ project, snapshot }: { project: ProjectView; snapshot?: ProcessSnapshot }) {
  const status = snapshot?.status ?? "idle";
  const running = status === "starting" || status === "running" || status === "stopping";
  const { pending, run } = useAction();

  return (
    <div className="flex items-center gap-2">
      <button
        type="button"
        onClick={() => void run("check", "run check", () => api.startCheck(project.id))}
        disabled={running || pending !== null || !project.exists}
        className={secondaryButton}
      >
        {running || pending === "check" ? (
          <Loader2 className="size-4 animate-spin" />
        ) : (
          <ShieldCheck className="size-4" />
        )}
        {running ? "Checking…" : "Run Check"}
      </button>
      {running && (
        <button
          type="button"
          onClick={() => void run("cancel", "cancel check", () => api.stopProcess(project.id, "check"))}
          disabled={status === "stopping"}
          title="Cancel check"
          className="rounded-md p-1.5 text-zinc-500 transition hover:bg-zinc-800 hover:text-red-400 disabled:opacity-40"
        >
          <X className="size-4" />
        </button>
      )}
      {!running && snapshot?.lastOutcome && (
        <OutcomeBadge
          outcome={snapshot.lastOutcome}
          labels={{ success: "Passed", failure: "Failed", cancelled: "Cancelled" }}
        />
      )}
      {status === "error" && snapshot?.message && (
        <span className="selectable max-w-72 truncate text-xs text-red-400" title={snapshot.message}>
          {snapshot.message}
        </span>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

const RENDER_PREFS_KEY = "hfc.renderOptions";
const QUALITIES: RenderQuality[] = ["draft", "looks", "delivery"];
const FORMATS: RenderFormat[] = ["mp4", "webm", "mov", "gif"];

function loadRenderOptions(): RenderOptions {
  try {
    const raw = window.localStorage.getItem(RENDER_PREFS_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<RenderOptions>;
      if (QUALITIES.includes(parsed.quality as RenderQuality) && FORMATS.includes(parsed.format as RenderFormat)) {
        return parsed as RenderOptions;
      }
    }
  } catch {
    // Ignore malformed preferences.
  }
  // `looks` is the CLI's default quality.
  return { quality: "looks", format: "mp4" };
}

function RenderControls({ project, snapshot }: { project: ProjectView; snapshot?: ProcessSnapshot }) {
  const status = snapshot?.status ?? "idle";
  const running = status === "starting" || status === "running" || status === "stopping";
  const [options, setOptions] = useState<RenderOptions>(loadRenderOptions);
  const { pending, run } = useAction();

  const updateOptions = (patch: Partial<RenderOptions>) => {
    const next = { ...options, ...patch };
    setOptions(next);
    window.localStorage.setItem(RENDER_PREFS_KEY, JSON.stringify(next));
  };

  const outcome = snapshot?.lastOutcome;
  const progress = snapshot?.progress ?? 0;

  return (
    <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
      <div className="flex items-center overflow-hidden rounded-md border border-zinc-800">
        <select
          value={options.quality}
          onChange={(event) => updateOptions({ quality: event.target.value as RenderQuality })}
          disabled={running}
          title="Quality"
          className="bg-zinc-950 px-2 py-1.5 text-xs text-zinc-300 outline-none disabled:opacity-50"
        >
          {QUALITIES.map((q) => (
            <option key={q} value={q}>
              {q}
            </option>
          ))}
        </select>
        <select
          value={options.format}
          onChange={(event) => updateOptions({ format: event.target.value as RenderFormat })}
          disabled={running}
          title="Format"
          className="border-l border-zinc-800 bg-zinc-950 px-2 py-1.5 text-xs text-zinc-300 uppercase outline-none disabled:opacity-50"
        >
          {FORMATS.map((f) => (
            <option key={f} value={f}>
              {f}
            </option>
          ))}
        </select>
      </div>

      {running ? (
        <button
          type="button"
          onClick={() => void run("cancel", "cancel render", () => api.stopProcess(project.id, "render"))}
          disabled={status === "stopping" || pending !== null}
          className={`${buttonBase} bg-zinc-800 text-zinc-100 hover:bg-red-600/80`}
        >
          {status === "stopping" ? <Loader2 className="size-4 animate-spin" /> : <X className="size-4" />}
          Cancel Render
        </button>
      ) : (
        <button
          type="button"
          onClick={() => void run("render", "start render", () => api.startRender(project.id, options))}
          disabled={pending !== null || !project.exists}
          className={`${buttonBase} bg-violet-600 text-white hover:bg-violet-500`}
        >
          {pending === "render" ? <Loader2 className="size-4 animate-spin" /> : <Film className="size-4" />}
          Render
        </button>
      )}

      {running && (
        <div className="flex min-w-48 flex-1 items-center gap-2">
          <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-zinc-800">
            <div
              className="h-full rounded-full bg-violet-500 transition-[width] duration-300"
              style={{ width: `${Math.max(2, Math.min(100, progress))}%` }}
            />
          </div>
          <span className="shrink-0 font-mono text-xs text-zinc-400 tabular-nums">{Math.round(progress)}%</span>
          {snapshot?.stage && <span className="shrink-0 text-xs text-zinc-500">{snapshot.stage}</span>}
        </div>
      )}

      {!running && outcome && (
        <>
          <OutcomeBadge
            outcome={outcome}
            labels={{ success: "Rendered", failure: "Render failed", cancelled: "Cancelled" }}
          />
          {outcome.result === "success" && outcome.outputPath && (
            <button
              type="button"
              onClick={() => void run("reveal", "reveal output", () => api.revealRenderOutput(outcome.outputPath!))}
              title={outcome.outputPath}
              className="inline-flex max-w-72 items-center gap-1.5 rounded-md bg-zinc-800 px-2.5 py-1 text-xs text-zinc-100 transition hover:bg-zinc-700"
            >
              <FolderOpen className="size-3.5 shrink-0" />
              <span className="truncate">Reveal Output · {fileName(outcome.outputPath)}</span>
            </button>
          )}
        </>
      )}
      {status === "error" && snapshot?.message && (
        <span className="selectable max-w-96 truncate text-xs text-red-400" title={snapshot.message}>
          {snapshot.message}
        </span>
      )}
    </div>
  );
}
