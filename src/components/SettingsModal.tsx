import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  FolderSearch,
  Loader2,
  RefreshCw,
  TerminalSquare,
  X,
  XCircle,
} from "lucide-react";
import { api, pickDirectory, pickFile } from "../services/tauri";
import { pushToast, toastError } from "../hooks/useToasts";
import type { AppSettings, CliTestResult, EnvironmentInfo, PathSource } from "../types";

interface SettingsModalProps {
  open: boolean;
  onClose: () => void;
}

const PATH_SOURCE_LABEL: Record<PathSource, string> = {
  loginShell: "login shell",
  registry: "Windows registry",
  inherited: "inherited environment (shell query failed)",
};

function sameSettings(a: AppSettings | null, b: AppSettings | null): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

export function SettingsModal({ open, onClose }: SettingsModalProps) {
  const [saved, setSaved] = useState<AppSettings | null>(null);
  const [draft, setDraft] = useState<AppSettings | null>(null);
  const [env, setEnv] = useState<EnvironmentInfo | null>(null);
  const [envLoading, setEnvLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<CliTestResult | null>(null);
  const [showPath, setShowPath] = useState(false);

  const loadEnv = useCallback(async (refresh: boolean) => {
    setEnvLoading(true);
    try {
      setEnv(await api.getEnvironmentInfo(refresh));
    } catch (error) {
      toastError("Could not read environment", error);
    } finally {
      setEnvLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    setTestResult(null);
    api
      .getSettings()
      .then((settings) => {
        setSaved(settings);
        setDraft(settings);
      })
      .catch((error) => toastError("Could not load settings", error));
    void loadEnv(false);
  }, [open, loadEnv]);

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const dirty = !sameSettings(saved, draft);

  /** Persists the draft; returns false when validation fails. */
  const save = async (): Promise<boolean> => {
    if (!draft) return false;
    setSaving(true);
    try {
      const stored = await api.updateSettings(draft);
      setSaved(stored);
      setDraft(stored);
      await loadEnv(false);
      return true;
    } catch (error) {
      toastError("Could not save settings", error);
      return false;
    } finally {
      setSaving(false);
    }
  };

  const testCli = async () => {
    if (dirty && !(await save())) return;
    setTesting(true);
    setTestResult(null);
    try {
      setTestResult(await api.testCli());
    } catch (error) {
      toastError("CLI test failed", error);
    } finally {
      setTesting(false);
    }
  };

  const update = (patch: Partial<AppSettings>) =>
    setDraft((current) => (current ? { ...current, ...patch } : current));

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-black/60 p-6 backdrop-blur-sm"
      onMouseDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <div className="flex max-h-full w-full max-w-2xl flex-col overflow-hidden rounded-xl border border-zinc-800 bg-zinc-900 shadow-2xl">
        <header className="flex items-center justify-between border-b border-zinc-800 px-5 py-3">
          <h2 className="text-sm font-semibold text-zinc-100">Settings</h2>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
          >
            <X className="size-4" />
          </button>
        </header>

        <div className="min-h-0 flex-1 space-y-6 overflow-y-auto px-5 py-4">
          {!draft ? (
            <p className="text-sm text-zinc-500">Loading…</p>
          ) : (
            <>
              <Section title="HyperFrames CLI">
                <PathField
                  label="Binary path override"
                  placeholder="Auto-detect from PATH"
                  value={draft.cliPathOverride ?? ""}
                  onChange={(value) => update({ cliPathOverride: value || null })}
                  onBrowse={async () => {
                    const file = await pickFile("Select the hyperframes executable");
                    if (file) update({ cliPathOverride: file });
                  }}
                />
                <PathField
                  label="Node bin directory (optional)"
                  placeholder="Use the Node found on PATH"
                  value={draft.nodeBinDirOverride ?? ""}
                  onChange={(value) => update({ nodeBinDirOverride: value || null })}
                  onBrowse={async () => {
                    const dir = await pickDirectory("Select the directory that contains node");
                    if (dir) update({ nodeBinDirOverride: dir });
                  }}
                />
                <Toggle
                  label="Fall back to npx when no global binary is found"
                  hint="Runs `npx --yes hyperframes@latest`. Slower to start than a global install."
                  checked={draft.allowNpxFallback}
                  onChange={(checked) => update({ allowNpxFallback: checked })}
                />
              </Section>

              <Section title="Preview">
                <Toggle
                  label="Open Studio in the browser when a preview starts"
                  checked={draft.openBrowserOnPreview}
                  onChange={(checked) => update({ openBrowserOnPreview: checked })}
                />
              </Section>

              <Section title="Window">
                <Toggle
                  label="Keep running in the tray when the window is closed"
                  hint="Previews keep running in the background. Use “Quit & Stop All” in the tray to exit."
                  checked={draft.closeToTray}
                  onChange={(checked) => update({ closeToTray: checked })}
                />
              </Section>

              <Section
                title="Detected environment"
                action={
                  <button
                    type="button"
                    onClick={() => void loadEnv(true)}
                    disabled={envLoading}
                    className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-xs text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100 disabled:opacity-50"
                  >
                    <RefreshCw className={`size-3 ${envLoading ? "animate-spin" : ""}`} /> Re-scan PATH
                  </button>
                }
              >
                {!env ? (
                  <p className="text-xs text-zinc-500">Resolving PATH…</p>
                ) : (
                  <dl className="selectable grid grid-cols-[8rem_1fr] gap-x-3 gap-y-1.5 text-xs">
                    <dt className="text-zinc-500">PATH source</dt>
                    <dd className="text-zinc-300">{PATH_SOURCE_LABEL[env.pathSource]}</dd>
                    <dt className="text-zinc-500">Node</dt>
                    <dd className="font-mono break-all text-zinc-300">{env.nodePath ?? "not found"}</dd>
                    <dt className="text-zinc-500">CLI</dt>
                    <dd className="font-mono break-all text-zinc-300">
                      {env.cli ? (
                        [env.cli.program, ...env.cli.prefixArgs].join(" ")
                      ) : (
                        <span className="text-red-400">{env.cliError}</span>
                      )}
                    </dd>
                    <dt className="text-zinc-500">PATH entries</dt>
                    <dd>
                      <button
                        type="button"
                        onClick={() => setShowPath((v) => !v)}
                        className="inline-flex items-center gap-1 text-zinc-400 hover:text-zinc-100"
                      >
                        {showPath ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
                        {env.pathEntries.length} directories
                      </button>
                      {showPath && (
                        <ol className="mt-1 max-h-40 space-y-0.5 overflow-y-auto rounded bg-zinc-950 p-2 font-mono text-[11px] text-zinc-400">
                          {env.pathEntries.map((entry) => (
                            <li key={entry} className="break-all">
                              {entry}
                            </li>
                          ))}
                        </ol>
                      )}
                    </dd>
                  </dl>
                )}
              </Section>

              {testResult && <TestResultCard result={testResult} />}
            </>
          )}
        </div>

        <footer className="flex items-center justify-between gap-2 border-t border-zinc-800 px-5 py-3">
          <button
            type="button"
            onClick={() => void testCli()}
            disabled={!draft || testing || saving}
            className="inline-flex items-center gap-1.5 rounded-md border border-zinc-700 px-3 py-1.5 text-sm text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-50"
          >
            {testing ? <Loader2 className="size-4 animate-spin" /> : <TerminalSquare className="size-4" />}
            Test CLI
          </button>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-md px-3 py-1.5 text-sm text-zinc-400 transition hover:text-zinc-100"
            >
              Close
            </button>
            <button
              type="button"
              onClick={async () => {
                if (await save()) pushToast("success", "Settings saved");
              }}
              disabled={!dirty || saving}
              className="rounded-md bg-emerald-600 px-3 py-1.5 text-sm font-medium text-white transition hover:bg-emerald-500 disabled:cursor-not-allowed disabled:opacity-40"
            >
              {saving ? "Saving…" : "Save"}
            </button>
          </div>
        </footer>
      </div>
    </div>
  );
}

function Section({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="space-y-3">
      <div className="flex items-center justify-between">
        <h3 className="text-[11px] font-medium tracking-wider text-zinc-500 uppercase">{title}</h3>
        {action}
      </div>
      {children}
    </section>
  );
}

function PathField({
  label,
  placeholder,
  value,
  onChange,
  onBrowse,
}: {
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  onBrowse: () => void;
}) {
  return (
    <label className="block space-y-1">
      <span className="text-xs text-zinc-400">{label}</span>
      <div className="flex gap-2">
        <input
          value={value}
          placeholder={placeholder}
          onChange={(event) => onChange(event.target.value)}
          spellCheck={false}
          className="min-w-0 flex-1 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-200 outline-none placeholder:font-sans placeholder:text-zinc-600 focus:border-emerald-600"
        />
        <button
          type="button"
          onClick={onBrowse}
          title="Browse…"
          className="rounded-md border border-zinc-800 px-2 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
        >
          <FolderSearch className="size-4" />
        </button>
      </div>
    </label>
  );
}

function Toggle({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="flex cursor-pointer items-start gap-3">
      <input
        type="checkbox"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
        className="mt-0.5 size-4 accent-emerald-500"
      />
      <span>
        <span className="block text-sm text-zinc-200">{label}</span>
        {hint && <span className="block text-xs text-zinc-500">{hint}</span>}
      </span>
    </label>
  );
}

function TestResultCard({ result }: { result: CliTestResult }) {
  return (
    <div
      className={`selectable rounded-lg border p-3 text-xs ${
        result.ok ? "border-emerald-800/70 bg-emerald-950/30" : "border-red-900/70 bg-red-950/30"
      }`}
    >
      <div className="mb-2 flex items-center gap-2 text-sm font-medium">
        {result.ok ? (
          <>
            <CheckCircle2 className="size-4 text-emerald-400" />
            <span className="text-emerald-300">HyperFrames {result.version}</span>
          </>
        ) : (
          <>
            <XCircle className="size-4 text-red-400" />
            <span className="text-red-300">CLI test failed</span>
          </>
        )}
        <span className="ml-auto text-[11px] font-normal text-zinc-500">{result.durationMs} ms</span>
      </div>
      <dl className="grid grid-cols-[6rem_1fr] gap-x-3 gap-y-1">
        {result.cli && (
          <>
            <dt className="text-zinc-500">Binary</dt>
            <dd className="font-mono break-all text-zinc-300">
              {[result.cli.program, ...result.cli.prefixArgs].join(" ")}
            </dd>
            <dt className="text-zinc-500">Source</dt>
            <dd className="text-zinc-300">{result.cli.source}</dd>
          </>
        )}
        <dt className="text-zinc-500">Node</dt>
        <dd className="text-zinc-300">
          {result.nodeVersion ? `v${result.nodeVersion}` : "unknown"}
          {result.nodePath && <span className="ml-2 font-mono text-zinc-500">{result.nodePath}</span>}
        </dd>
      </dl>
      {result.error && <p className="mt-2 break-words text-red-300">{result.error}</p>}
      {result.warnings.length > 0 && (
        <ul className="mt-2 space-y-1 text-amber-300">
          {result.warnings.map((warning) => (
            <li key={warning}>• {warning}</li>
          ))}
        </ul>
      )}
    </div>
  );
}
