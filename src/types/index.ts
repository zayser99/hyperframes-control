// TypeScript mirrors of the Rust DTOs in `src-tauri/src/models.rs`.
// Keep both sides in sync: Rust serializes every struct in camelCase.

/** Typed error returned by every IPC command (`AppError` in Rust). */
export type AppErrorKind =
  | "io"
  | "serialization"
  | "projectNotFound"
  | "invalidPath"
  | "invalidInput"
  | "cliNotFound"
  | "process"
  | "invalidState"
  | "unknown";

export interface AppError {
  kind: AppErrorKind;
  message: string;
}

// ---------------------------------------------------------------------------
// Projects & settings
// ---------------------------------------------------------------------------

export interface Project {
  id: string;
  name: string;
  /** Absolute, canonicalized directory path. */
  path: string;
  preferredPort: number | null;
  /** UNIX time in milliseconds. */
  lastUsedAt: number | null;
  createdAt: number;
}

export interface ProjectView extends Project {
  /** Whether the directory still exists on disk. */
  exists: boolean;
  /** Whether the directory contains `index.html` or `hyperframes.json`. */
  looksLikeProject: boolean;
}

/** `hyperframes init --resolution` presets. */
export type ProjectResolution =
  | "landscape"
  | "portrait"
  | "square"
  | "landscape-1440p"
  | "portrait-1440p"
  | "square-1440p"
  | "landscape-4k"
  | "portrait-4k"
  | "square-4k";

/** Mirrors `CreateProjectRequest` in models.rs. */
export interface CreateProjectRequest {
  parentDir: string;
  name: string;
  /** null = the CLI default: a video's own shape, else the template's (1920×1080). */
  resolution: ProjectResolution | null;
  /** Registry example; null or "blank" = the blank starter. */
  example: string | null;
  /** Absolute path of a video (`--video`) or audio file (`--audio`); excludes `example`. */
  media: string | null;
  /** Transcribe the media's speech with whisper (~1 GB download the first time). */
  transcribe: boolean;
  /** Transcription language (`en`, `es`, …); null = detect. */
  language: string | null;
  tailwind: boolean;
  installSkills: boolean;
}

/** Mirrors `DroppedKind` in models.rs. */
export type DroppedKind = "project" | "emptyFolder" | "folder" | "video" | "audio" | "other";

export interface DroppedItem {
  path: string;
  name: string;
  parent: string | null;
  kind: DroppedKind;
}

/** One line of `hyperframes doctor --json`. */
export interface DoctorCheck {
  name: string;
  ok: boolean;
  detail: string;
  /** How to fix it: a command, a URL or a sentence. */
  hint: string | null;
  /** Not needed to preview, check or render. */
  optional: boolean;
}

export interface DoctorReport {
  /** Every required check passed. */
  ok: boolean;
  platform: string;
  arch: string;
  checks: DoctorCheck[];
  durationMs: number;
}

export type OpenTargetKind = "files" | "editor" | "terminal" | "agent";

export interface OpenTarget {
  id: string;
  label: string;
  kind: OpenTargetKind;
}

export interface AppSettings {
  cliPathOverride: string | null;
  nodeBinDirOverride: string | null;
  allowNpxFallback: boolean;
  openBrowserOnPreview: boolean;
  /** Closing the window hides it; the app keeps running in the tray. */
  closeToTray: boolean;
  activeProjectId: string | null;
}

// ---------------------------------------------------------------------------
// Environment & CLI discovery
// ---------------------------------------------------------------------------

export type PathSource = "loginShell" | "registry" | "inherited";
export type CliLaunchKind = "direct" | "npx";
export type CliSource = "override" | "path" | "npxFallback";

export interface CliResolution {
  kind: CliLaunchKind;
  source: CliSource;
  program: string;
  prefixArgs: string[];
}

export interface EnvironmentInfo {
  platform: string;
  pathSource: PathSource;
  pathEntries: string[];
  nodePath: string | null;
  cli: CliResolution | null;
  cliError: string | null;
}

export interface CliTestResult {
  ok: boolean;
  cli: CliResolution | null;
  version: string | null;
  nodePath: string | null;
  nodeVersion: string | null;
  warnings: string[];
  error: string | null;
  durationMs: number;
}

// ---------------------------------------------------------------------------
// Managed processes
// ---------------------------------------------------------------------------

export type ProcessKind = "preview" | "check" | "render";
export type ProcessStatus = "idle" | "starting" | "running" | "stopping" | "error";
export type LogStream = "stdout" | "stderr" | "system";
export type RunResult = "success" | "failure" | "cancelled";

/** One ANSI-stripped output line (batched on the `process-log` event). */
export interface LogLine {
  /** App-wide monotonic sequence number. */
  seq: number;
  projectId: string;
  kind: ProcessKind;
  stream: LogStream;
  text: string;
  /** UNIX time in milliseconds. */
  ts: number;
  /** Progress redraw: the next line on the same stream replaces this one. */
  transient: boolean;
}

export interface RunOutcome {
  result: RunResult;
  exitCode: number | null;
  finishedAt: number;
  durationMs: number;
  /** Render only: output file written on success. */
  outputPath: string | null;
}

/** State of one (project, kind) process slot (the `process-status` event). */
export interface ProcessSnapshot {
  projectId: string;
  kind: ProcessKind;
  status: ProcessStatus;
  pid: number | null;
  url: string | null;
  startedAt: number | null;
  command: string | null;
  message: string | null;
  lastOutcome: RunOutcome | null;
  /** Render only: overall progress 0-100. */
  progress: number | null;
  /** Render only: current stage label. */
  stage: string | null;
  /** Render only: output file of the current run. */
  outputPath: string | null;
}

// ---------------------------------------------------------------------------
// Render options
// ---------------------------------------------------------------------------

export type RenderQuality = "draft" | "looks" | "delivery";
export type RenderFormat = "mp4" | "webm" | "mov" | "gif";

export interface RenderOptions {
  quality: RenderQuality;
  format: RenderFormat;
}

// ---------------------------------------------------------------------------
// Orphan processes
// ---------------------------------------------------------------------------

export type OrphanRole = "preview" | "check" | "render" | "warmCheck" | "helper" | "browser" | "other";

export interface OrphanProcess {
  pid: number;
  /** Seconds since the epoch; identifies the PID safely. */
  startTime: number;
  role: OrphanRole;
  subcommand: string | null;
  command: string;
  cwd: string | null;
  port: number | null;
  url: string | null;
  projectId: string | null;
  processCount: number;
  memoryBytes: number;
  /** Helpers that exit by themselves (warm check, background workers). */
  autoExits: boolean;
}

export interface OrphanTarget {
  pid: number;
  startTime: number;
}

export interface OrphanKillReport {
  killed: number[];
  failed: { pid: number; reason: string }[];
}
