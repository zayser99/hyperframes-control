// System check: what HyperFrames needs (Node.js, FFmpeg, Chrome…) from
// `hyperframes doctor --json`, with a one-click fix or a copyable command for
// whatever is missing. Opens by itself on first launch.

import { useEffect, useState, type ReactNode } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronRight,
  Copy,
  Download,
  ExternalLink,
  Info,
  Loader2,
  RefreshCw,
  Settings,
  ShieldCheck,
  X,
  XCircle,
} from "lucide-react";
import { api, copyToClipboard, onSetupProgress, subscribe } from "../services/tauri";
import { pushToast, toastError } from "../hooks/useToasts";
import { problems, useSystemCheck } from "../hooks/useSystemCheck";
import type { DoctorCheck, DoctorReport } from "../types";

/** Shown first; the other required checks go under "More details". */
const KEY_CHECKS = ["Node.js", "FFmpeg", "FFprobe", "Chrome", "Disk", "Version"];

/** What each optional extra is for, in plain words. */
const OPTIONAL_PURPOSE: Record<string, string> = {
  "whisper-cpp": "Transcribes speech for captions",
  "TTS (Kokoro)": "Generates voiceovers locally",
  "BGM (MusicGen)": "Generates background music locally",
  Docker: "Reproducible renders in a container",
  "Docker running": "Reproducible renders in a container",
};

const NODE_URL = "https://nodejs.org/en/download";

export function SystemCheckModal({
  open,
  onClose,
  onOpenSettings,
}: {
  open: boolean;
  onClose: () => void;
  onOpenSettings: () => void;
}) {
  if (!open) return null;
  return <SystemCheckDialog onClose={onClose} onOpenSettings={onOpenSettings} />;
}

function SystemCheckDialog({ onClose, onOpenSettings }: { onClose: () => void; onOpenSettings: () => void }) {
  const { state, run } = useSystemCheck();
  const running = state.status === "running";
  const report = state.status === "done" ? state.report : state.status === "running" ? state.previous : null;

  useEffect(() => {
    if (state.status === "idle") void run();
  }, [state.status, run]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-black/60 p-6 backdrop-blur-sm"
      onMouseDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <div className="flex max-h-full w-full max-w-xl flex-col overflow-hidden rounded-xl border border-zinc-800 bg-zinc-900 shadow-2xl">
        <header className="flex items-center justify-between border-b border-zinc-800 px-5 py-3">
          <h2 className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
            <ShieldCheck className="size-4 text-emerald-400" /> System check
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
          >
            <X className="size-4" />
          </button>
        </header>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
          {state.status === "error" ? (
            <CliMissing message={state.message} onOpenSettings={onOpenSettings} />
          ) : report ? (
            <ReportView report={report} onFixed={() => void run()} />
          ) : (
            <div className="flex flex-col items-center gap-3 py-12 text-sm text-zinc-400">
              <Loader2 className="size-6 animate-spin text-zinc-500" />
              Checking Node.js, FFmpeg, Chrome…
            </div>
          )}
        </div>

        <footer className="flex items-center gap-2 border-t border-zinc-800 px-5 py-3">
          <p className="mr-auto text-[11px] text-zinc-500">
            {report ? `hyperframes doctor · ${(report.durationMs / 1000).toFixed(1)} s` : "hyperframes doctor"}
          </p>
          <button
            type="button"
            onClick={() => void run()}
            disabled={running}
            className="inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 text-sm text-zinc-300 transition hover:text-zinc-50 disabled:opacity-50"
          >
            <RefreshCw className={`size-3.5 ${running ? "animate-spin" : ""}`} />
            {running ? "Checking…" : "Check again"}
          </button>
          <button
            type="button"
            onClick={onClose}
            className="rounded-md bg-emerald-600 px-3 py-1.5 text-sm font-medium text-white transition hover:bg-emerald-500"
          >
            Done
          </button>
        </footer>
      </div>
    </div>
  );
}

function ReportView({ report, onFixed }: { report: DoctorReport; onFixed: () => void }) {
  const failing = problems(report);
  const required = report.checks.filter((c) => !c.optional);
  const key = required.filter((c) => KEY_CHECKS.includes(c.name) || !c.ok);
  key.sort((a, b) => keyIndex(a) - keyIndex(b));
  const more = required.filter((c) => !key.includes(c));
  const optional = report.checks.filter((c) => c.optional && c.name !== "Version");

  return (
    <>
      {failing.length === 0 && report.ok ? (
        <Summary tone="ok" title="Ready to go">
          Everything needed to create, preview, check and render videos is installed.
        </Summary>
      ) : (
        <Summary tone="warn" title={`${Math.max(failing.length, 1)} thing${failing.length === 1 ? "" : "s"} to fix`}>
          HyperFrames needs {failing.map((c) => c.name).join(", ") || "a few things"} before it can render.
        </Summary>
      )}

      <div className="divide-y divide-zinc-800/80 rounded-lg border border-zinc-800">
        {key.map((check, index) => (
          <CheckRow key={check.name} check={check} onFixed={onFixed} sameFixAs={sameFixAs(key, index)} />
        ))}
      </div>

      {optional.length > 0 && (
        <Collapsible title={`Optional extras (${optional.filter((c) => c.ok).length}/${optional.length} installed)`}>
          <div className="divide-y divide-zinc-800/80 rounded-lg border border-zinc-800">
            {optional.map((check) => (
              <CheckRow key={check.name} check={check} onFixed={onFixed} optional />
            ))}
          </div>
        </Collapsible>
      )}
      {more.length > 0 && (
        <Collapsible title="More details">
          <div className="divide-y divide-zinc-800/80 rounded-lg border border-zinc-800">
            {more.map((check) => (
              <CheckRow key={check.name} check={check} onFixed={onFixed} />
            ))}
          </div>
        </Collapsible>
      )}
    </>
  );
}

/** FFmpeg and FFprobe share `brew install ffmpeg`: show the fix once. */
function sameFixAs(checks: DoctorCheck[], index: number): string | undefined {
  const check = checks[index];
  if (check.ok || !check.hint) return undefined;
  return checks.slice(0, index).find((other) => !other.ok && other.hint === check.hint)?.name;
}

function keyIndex(check: DoctorCheck): number {
  const index = KEY_CHECKS.indexOf(check.name);
  return index === -1 ? KEY_CHECKS.length : index;
}

/** Chrome is reported ok before it is downloaded: render fetches it on first use. */
function chromePending(check: DoctorCheck): boolean {
  return check.name === "Chrome" && /not downloaded/i.test(check.detail);
}

function CheckRow({
  check,
  onFixed,
  optional,
  sameFixAs,
}: {
  check: DoctorCheck;
  onFixed: () => void;
  optional?: boolean;
  /** Another check with the same fix, shown above. */
  sameFixAs?: string;
}) {
  const pending = chromePending(check);
  const icon = check.ok ? (
    pending ? (
      <Info className="size-4 text-sky-400" />
    ) : (
      <CheckCircle2 className="size-4 text-emerald-400" />
    )
  ) : optional ? (
    <span className="mx-1 block size-2 rounded-full bg-zinc-600" />
  ) : (
    <XCircle className="size-4 text-red-400" />
  );
  const purpose = optional ? OPTIONAL_PURPOSE[check.name] : undefined;
  const showFix = check.hint && (!check.ok || pending);

  return (
    <div className="space-y-2 px-3 py-2.5">
      <div className="flex items-start gap-2.5">
        <span className="mt-0.5 flex size-4 shrink-0 items-center justify-center">{icon}</span>
        <div className="min-w-0 flex-1">
          <p className="text-sm text-zinc-200">
            {check.name}
            {purpose && <span className="ml-2 text-xs text-zinc-500">{purpose}</span>}
          </p>
          <p className="selectable truncate text-xs text-zinc-500" title={check.detail}>
            {check.detail}
          </p>
        </div>
      </div>
      {showFix && check.hint && sameFixAs && (
        <p className="pl-6 text-xs text-zinc-500">Fixed by the same command as {sameFixAs}.</p>
      )}
      {showFix && check.hint && !sameFixAs && <Fix check={check} hint={check.hint} onFixed={onFixed} />}
    </div>
  );
}

/** One-click fix, link or copyable command, depending on the hint. */
function Fix({ check, hint, onFixed }: { check: DoctorCheck; hint: string; onFixed: () => void }) {
  if (/browser ensure/.test(hint)) return <DownloadChrome pending={chromePending(check)} onDone={onFixed} />;
  const url = hint.match(/https?:\/\/\S+/)?.[0];
  if (url) {
    return (
      <div className="pl-6">
        <button
          type="button"
          onClick={() => void openUrl(url).catch((err: unknown) => toastError("Could not open the link", err))}
          className="inline-flex items-center gap-1.5 rounded-md border border-zinc-700 px-2.5 py-1 text-xs text-zinc-200 transition hover:bg-zinc-800"
        >
          <ExternalLink className="size-3.5" /> Open install instructions
        </button>
      </div>
    );
  }
  const command = hint.replace(/^Run:\s*/i, "").trim();
  const looksLikeCommand = /^(brew|pip3?|npm|npx|pnpm|winget|choco|scoop|sudo|apt(-get)?|dnf|pacman)\s/.test(command);
  if (!looksLikeCommand) return <p className="pl-6 text-xs text-zinc-400">{hint}</p>;
  return (
    <div className="flex items-center gap-2 pl-6">
      <code className="selectable min-w-0 flex-1 truncate rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-200">
        {command}
      </code>
      <button
        type="button"
        title="Copy, then paste it in a terminal"
        onClick={() =>
          void copyToClipboard(command)
            .then(() => pushToast("success", "Command copied", "Paste it in a terminal, then press Check again."))
            .catch((err: unknown) => toastError("Could not copy", err))
        }
        className="inline-flex shrink-0 items-center gap-1.5 rounded-md border border-zinc-700 px-2.5 py-1.5 text-xs text-zinc-200 transition hover:bg-zinc-800"
      >
        <Copy className="size-3.5" /> Copy
      </button>
    </div>
  );
}

function DownloadChrome({ pending, onDone }: { pending: boolean; onDone: () => void }) {
  const [busy, setBusy] = useState(false);
  const [line, setLine] = useState<string | null>(null);
  useEffect(() => (busy ? subscribe(() => onSetupProgress(setLine)) : undefined), [busy]);

  const start = async () => {
    setBusy(true);
    setLine(null);
    try {
      await api.ensureBrowser();
      pushToast("success", "Chrome is ready", "Renders can start right away.");
      onDone();
    } catch (err) {
      toastError("Could not download Chrome", err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex items-center gap-3 pl-6">
      <button
        type="button"
        onClick={() => void start()}
        disabled={busy}
        className="inline-flex shrink-0 items-center gap-1.5 rounded-md border border-zinc-700 px-2.5 py-1 text-xs text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-60"
      >
        {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Download className="size-3.5" />}
        {busy ? "Downloading…" : pending ? "Download now" : "Download Chrome"}
      </button>
      <span className="min-w-0 truncate font-mono text-[11px] text-zinc-500" title={line ?? undefined}>
        {busy ? (line ?? "hyperframes browser ensure") : pending ? "Otherwise the first render downloads it (~100 MB)." : ""}
      </span>
    </div>
  );
}

function CliMissing({ message, onOpenSettings }: { message: string; onOpenSettings: () => void }) {
  return (
    <>
      <Summary tone="error" title="HyperFrames could not run">
        It runs on Node.js 22 or newer. Install Node.js (it includes npx), then press Check again. If it is installed
        somewhere unusual, set its folder in Settings.
      </Summary>
      <p className="selectable rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] break-words text-zinc-400">
        {message}
      </p>
      <div className="flex gap-2">
        <button
          type="button"
          onClick={() => void openUrl(NODE_URL).catch((err: unknown) => toastError("Could not open the link", err))}
          className="inline-flex items-center gap-1.5 rounded-md border border-zinc-700 px-2.5 py-1.5 text-xs text-zinc-200 transition hover:bg-zinc-800"
        >
          <ExternalLink className="size-3.5" /> Get Node.js
        </button>
        <button
          type="button"
          onClick={onOpenSettings}
          className="inline-flex items-center gap-1.5 rounded-md border border-zinc-700 px-2.5 py-1.5 text-xs text-zinc-200 transition hover:bg-zinc-800"
        >
          <Settings className="size-3.5" /> Open Settings
        </button>
      </div>
    </>
  );
}

function Summary({ tone, title, children }: { tone: "ok" | "warn" | "error"; title: string; children: ReactNode }) {
  const styles = {
    ok: { box: "border-emerald-900/60 bg-emerald-950/30", icon: <CheckCircle2 className="size-5 text-emerald-400" /> },
    warn: { box: "border-amber-900/60 bg-amber-950/30", icon: <AlertTriangle className="size-5 text-amber-400" /> },
    error: { box: "border-red-900/70 bg-red-950/40", icon: <XCircle className="size-5 text-red-400" /> },
  }[tone];
  return (
    <div className={`flex gap-3 rounded-lg border p-3 ${styles.box}`}>
      <span className="shrink-0">{styles.icon}</span>
      <div>
        <p className="text-sm font-medium text-zinc-100">{title}</p>
        <p className="text-xs text-zinc-400">{children}</p>
      </div>
    </div>
  );
}

function Collapsible({ title, children }: { title: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="space-y-2">
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
        className="flex items-center gap-1 text-xs text-zinc-400 hover:text-zinc-200"
      >
        <ChevronRight className={`size-3.5 transition ${open ? "rotate-90" : ""}`} />
        {title}
      </button>
      {open && children}
    </div>
  );
}
