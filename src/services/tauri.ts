// Typed wrappers around the Tauri IPC commands defined in `src-tauri/src/commands.rs`.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { ask, open } from "@tauri-apps/plugin-dialog";
import type {
  AppError,
  AppErrorKind,
  AppSettings,
  CliTestResult,
  CreateProjectRequest,
  EnvironmentInfo,
  LogLine,
  OrphanKillReport,
  OrphanProcess,
  OrphanTarget,
  ProcessKind,
  ProcessSnapshot,
  ProjectView,
  RenderOptions,
} from "../types";

const KNOWN_ERROR_KINDS: ReadonlySet<string> = new Set<AppErrorKind>([
  "io",
  "serialization",
  "projectNotFound",
  "invalidPath",
  "invalidInput",
  "cliNotFound",
  "process",
  "invalidState",
]);

/** Normalizes anything thrown by `invoke` (or elsewhere) into an `AppError`. */
export function toAppError(error: unknown): AppError {
  if (error && typeof error === "object" && "kind" in error && "message" in error) {
    const { kind, message } = error as { kind: unknown; message: unknown };
    return {
      kind: typeof kind === "string" && KNOWN_ERROR_KINDS.has(kind) ? (kind as AppErrorKind) : "unknown",
      message: String(message),
    };
  }
  if (error instanceof Error) return { kind: "unknown", message: error.message };
  return { kind: "unknown", message: String(error) };
}

export function errorMessage(error: unknown): string {
  return toAppError(error).message;
}

export const api = {
  // -- Environment & CLI ---------------------------------------------------
  getEnvironmentInfo: (refresh = false) =>
    invoke<EnvironmentInfo>("get_environment_info", { refresh }),
  testCli: () => invoke<CliTestResult>("test_cli"),

  // -- Settings ------------------------------------------------------------
  getSettings: () => invoke<AppSettings>("get_settings"),
  updateSettings: (settings: AppSettings) =>
    invoke<AppSettings>("update_settings", { settings }),
  setActiveProject: (id: string | null) => invoke<void>("set_active_project", { id }),

  // -- Projects ------------------------------------------------------------
  listProjects: () => invoke<ProjectView[]>("list_projects"),
  addProject: (path: string) => invoke<ProjectView>("add_project", { path }),
  /** Runs `hyperframes init`, adds the project and makes it active. */
  createProject: (request: CreateProjectRequest) => invoke<ProjectView>("create_project", { request }),
  renameProject: (id: string, name: string) =>
    invoke<ProjectView>("rename_project", { id, name }),
  setProjectPort: (id: string, port: number | null) =>
    invoke<ProjectView>("set_project_port", { id, port }),
  touchProject: (id: string) => invoke<ProjectView>("touch_project", { id }),
  removeProject: (id: string) => invoke<void>("remove_project", { id }),
  revealProject: (id: string) => invoke<void>("reveal_project", { id }),

  // -- Managed processes -----------------------------------------------------
  listProcesses: () => invoke<ProcessSnapshot[]>("list_processes"),
  startPreview: (projectId: string) => invoke<ProcessSnapshot>("start_preview", { projectId }),
  restartPreview: (projectId: string) =>
    invoke<ProcessSnapshot>("restart_preview", { projectId }),
  stopProcess: (projectId: string, kind: ProcessKind) =>
    invoke<ProcessSnapshot>("stop_process", { projectId, kind }),
  openPreviewUrl: (url: string) => invoke<void>("open_preview_url", { url }),
  startCheck: (projectId: string) => invoke<ProcessSnapshot>("start_check", { projectId }),
  startRender: (projectId: string, options: RenderOptions) =>
    invoke<ProcessSnapshot>("start_render", { projectId, options }),
  revealRenderOutput: (path: string) => invoke<void>("reveal_render_output", { path }),

  // -- Orphan processes ------------------------------------------------------
  scanOrphans: () => invoke<OrphanProcess[]>("scan_orphans"),
  killOrphans: (targets: OrphanTarget[]) => invoke<OrphanKillReport>("kill_orphans", { targets }),
  killAllOrphans: () => invoke<OrphanKillReport>("kill_all_orphans"),
};

// ---------------------------------------------------------------------------
// Backend events (names mirror `process_manager.rs`)
// ---------------------------------------------------------------------------

export const EVENTS = {
  processLog: "process-log",
  processStatus: "process-status",
  /** Errors raised by native actions (tray menu), shown as toasts. */
  appError: "app-error",
} as const;

export function onAppError(handler: (error: { title: string; message: string }) => void): Promise<UnlistenFn> {
  return listen<{ title: string; message: string }>(EVENTS.appError, (event) => handler(event.payload));
}

export function onProcessLog(handler: (lines: LogLine[]) => void): Promise<UnlistenFn> {
  return listen<LogLine[]>(EVENTS.processLog, (event) => handler(event.payload));
}

export function onProcessStatus(handler: (snapshot: ProcessSnapshot) => void): Promise<UnlistenFn> {
  return listen<ProcessSnapshot>(EVENTS.processStatus, (event) => handler(event.payload));
}

/** Copies text, falling back to a hidden textarea when the async API is unavailable. */
export async function copyToClipboard(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    const area = document.createElement("textarea");
    area.value = text;
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    area.remove();
    if (!ok) throw new Error("Clipboard is not available");
  }
}

// ---------------------------------------------------------------------------
// Native dialogs
// ---------------------------------------------------------------------------

export async function pickDirectory(title: string): Promise<string | null> {
  const selected = await open({ directory: true, multiple: false, title });
  return typeof selected === "string" ? selected : null;
}

export async function pickFile(title: string): Promise<string | null> {
  const selected = await open({ directory: false, multiple: false, title });
  return typeof selected === "string" ? selected : null;
}

export function confirmDialog(message: string, title: string, okLabel = "OK"): Promise<boolean> {
  return ask(message, { title, kind: "warning", okLabel, cancelLabel: "Cancel" });
}
