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
  DoctorReport,
  DroppedItem,
  EnvironmentInfo,
  LogLine,
  OrphanKillReport,
  OrphanProcess,
  OrphanTarget,
  OpenTarget,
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
  /** `hyperframes doctor --json`. */
  runDoctor: () => invoke<DoctorReport>("run_doctor"),
  /** `hyperframes browser ensure`; progress arrives as `setup-progress`. */
  ensureBrowser: () => invoke<string>("ensure_browser"),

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
  /** Classifies paths dropped on the window. */
  inspectPaths: (paths: string[]) => invoke<DroppedItem[]>("inspect_paths", { paths }),
  listOpenTargets: () => invoke<OpenTarget[]>("list_open_targets"),
  openProjectIn: (id: string, target: string) => invoke<void>("open_project_in", { id, target }),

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
  /** Output lines of `hyperframes init` (payload: the line). */
  createProgress: "create-project-progress",
  /** Output lines of `hyperframes browser ensure`. */
  setupProgress: "setup-progress",
} as const;

export function onCreateProgress(handler: (line: string) => void): Promise<UnlistenFn> {
  return listen<string>(EVENTS.createProgress, (event) => handler(event.payload));
}

export function onSetupProgress(handler: (line: string) => void): Promise<UnlistenFn> {
  return listen<string>(EVENTS.setupProgress, (event) => handler(event.payload));
}

/** Subscribes for the lifetime of a React effect (handles the async unlisten). */
export function subscribe(start: () => Promise<UnlistenFn>): () => void {
  let disposed = false;
  let unlisten: UnlistenFn | undefined;
  void start().then((fn) => {
    if (disposed) fn();
    else unlisten = fn;
  });
  return () => {
    disposed = true;
    unlisten?.();
  };
}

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

/** Formats `hyperframes init --video` / `--audio` accept. */
export const VIDEO_EXTENSIONS = ["mp4", "webm", "mov"];
export const AUDIO_EXTENSIONS = ["mp3", "wav", "m4a"];

export function mediaKindOf(path: string): "video" | "audio" | null {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  if (VIDEO_EXTENSIONS.includes(ext)) return "video";
  if (AUDIO_EXTENSIONS.includes(ext)) return "audio";
  return null;
}

export async function pickMediaFile(): Promise<string | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    title: "Start from a video or audio file",
    filters: [
      { name: "Video or audio", extensions: [...VIDEO_EXTENSIONS, ...AUDIO_EXTENSIONS] },
      { name: "Video", extensions: VIDEO_EXTENSIONS },
      { name: "Audio", extensions: AUDIO_EXTENSIONS },
    ],
  });
  return typeof selected === "string" ? selected : null;
}

export function confirmDialog(message: string, title: string, okLabel = "OK"): Promise<boolean> {
  return ask(message, { title, kind: "warning", okLabel, cancelLabel: "Cancel" });
}
