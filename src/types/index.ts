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

export interface AppSettings {
  cliPathOverride: string | null;
  nodeBinDirOverride: string | null;
  allowNpxFallback: boolean;
  openBrowserOnPreview: boolean;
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
}
