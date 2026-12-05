import { useState } from "react";
import { Check, Copy, ExternalLink, Loader2, Play, RotateCw, Square } from "lucide-react";
import { api, copyToClipboard } from "../services/tauri";
import { toastError } from "../hooks/useToasts";
import type { ProjectProcesses } from "../hooks/useProcessEvents";
import type { ProjectView } from "../types";
import { STATUS_LABEL, StatusDot } from "./StatusDot";

interface ControlBarProps {
  project: ProjectView;
  processes: ProjectProcesses;
}

type PendingAction = "start" | "stop" | "restart" | null;

export function ControlBar({ project, processes }: ControlBarProps) {
  const preview = processes.preview;
  const status = preview?.status ?? "idle";
  const [pending, setPending] = useState<PendingAction>(null);
  const [copied, setCopied] = useState(false);

  const run = async (action: Exclude<PendingAction, null>) => {
    setPending(action);
    try {
      if (action === "start") await api.startPreview(project.id);
      if (action === "stop") await api.stopProcess(project.id, "preview");
      if (action === "restart") await api.restartPreview(project.id);
    } catch (error) {
      toastError(`Could not ${action} preview`, error);
    } finally {
      setPending(null);
    }
  };

  const openUrl = async (url: string) => {
    try {
      await api.openPreviewUrl(url);
    } catch (error) {
      toastError("Could not open the browser", error);
    }
  };

  const copyUrl = async (url: string) => {
    try {
      await copyToClipboard(url);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      toastError("Could not copy URL", error);
    }
  };

  const busy = pending !== null;
  const canStart = (status === "idle" || status === "error") && project.exists;
  const canStop = status === "starting" || status === "running";

  return (
    <div className="space-y-2 border-b border-zinc-800/80 px-6 py-3">
      <div className="flex flex-wrap items-center gap-2">
        {status === "idle" || status === "error" ? (
          <button
            type="button"
            onClick={() => void run("start")}
            disabled={!canStart || busy}
            className="inline-flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-sm font-medium text-white transition hover:bg-emerald-500 disabled:cursor-not-allowed disabled:opacity-40"
          >
            {pending === "start" ? <Loader2 className="size-4 animate-spin" /> : <Play className="size-4" />}
            Start Preview
          </button>
        ) : (
          <button
            type="button"
            onClick={() => void run("stop")}
            disabled={!canStop || busy}
            className="inline-flex items-center gap-1.5 rounded-md bg-zinc-800 px-3 py-1.5 text-sm font-medium text-zinc-100 transition hover:bg-red-600/80 disabled:cursor-not-allowed disabled:opacity-40"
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
          onClick={() => void run("restart")}
          disabled={status !== "running" || busy}
          title="Restart preview"
          className="inline-flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1.5 text-sm text-zinc-300 transition hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-40"
        >
          <RotateCw className={`size-4 ${pending === "restart" ? "animate-spin" : ""}`} />
          Restart
        </button>

        <div className="ml-1 flex items-center gap-2 text-xs text-zinc-400">
          <StatusDot status={status} />
          <span>Preview: {STATUS_LABEL[status]}</span>
          {preview?.pid != null && <span className="font-mono text-zinc-600">PID {preview.pid}</span>}
        </div>

        {preview?.url && (
          <div className="ml-auto flex items-center gap-1 rounded-md border border-zinc-800 bg-zinc-950 py-0.5 pr-0.5 pl-2.5">
            <span className="selectable max-w-80 truncate font-mono text-xs text-emerald-300" title={preview.url}>
              {preview.url}
            </span>
            <button
              type="button"
              onClick={() => void copyUrl(preview.url!)}
              title="Copy URL"
              className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
            >
              {copied ? <Check className="size-3.5 text-emerald-400" /> : <Copy className="size-3.5" />}
            </button>
            <button
              type="button"
              onClick={() => void openUrl(preview.url!)}
              className="inline-flex items-center gap-1 rounded bg-zinc-800 px-2 py-1 text-xs text-zinc-100 transition hover:bg-zinc-700"
            >
              <ExternalLink className="size-3.5" /> Open in Browser
            </button>
          </div>
        )}
      </div>

      {status === "error" && preview?.message && (
        <p className="selectable text-xs break-words text-red-400">{preview.message}</p>
      )}
    </div>
  );
}
