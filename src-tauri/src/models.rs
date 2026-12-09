//! Shared DTOs and error types exchanged between the Rust backend and the frontend.
//!
//! Every struct here is serialized in camelCase so the TypeScript mirrors in
//! `src/types/index.ts` can use idiomatic field names.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Typed, serializable error returned by every IPC command.
///
/// Serialized as `{ "kind": "...", "message": "..." }`.
#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum AppError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("Serialization error: {0}")]
    Serialization(String),
    #[error("Project not found: {0}")]
    ProjectNotFound(String),
    #[error("Invalid path: {0}")]
    InvalidPath(String),
    #[error("Invalid input: {0}")]
    InvalidInput(String),
    #[error("HyperFrames CLI not found: {0}")]
    CliNotFound(String),
    #[error("Process error: {0}")]
    Process(String),
    #[error("Invalid state: {0}")]
    InvalidState(String),
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        AppError::Io(err.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        AppError::Serialization(err.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

// ---------------------------------------------------------------------------
// Projects & settings (persisted)
// ---------------------------------------------------------------------------

/// A HyperFrames project directory registered in the app.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Absolute, canonicalized path to the project directory.
    pub path: String,
    #[serde(default)]
    pub preferred_port: Option<u16>,
    #[serde(default)]
    pub last_used_at: Option<u64>,
    #[serde(default)]
    pub created_at: u64,
}

/// Project as returned to the frontend, enriched with live filesystem facts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    #[serde(flatten)]
    pub project: Project,
    /// Whether the directory still exists on disk.
    pub exists: bool,
    /// Whether the directory looks like a HyperFrames project
    /// (contains `index.html` or `hyperframes.json`).
    pub looks_like_project: bool,
}

/// User-editable application settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    /// Absolute path to a `hyperframes` executable; overrides PATH discovery.
    pub cli_path_override: Option<String>,
    /// Extra directory (containing `node`) prepended to PATH for spawned processes.
    pub node_bin_dir_override: Option<String>,
    /// When no `hyperframes` binary is found, run it through `npx --yes hyperframes@latest`.
    pub allow_npx_fallback: bool,
    /// Open Studio in the default browser when a preview starts.
    pub open_browser_on_preview: bool,
    /// Closing the window hides it; the app keeps running in the tray / menu bar.
    pub close_to_tray: bool,
    /// Last selected project, restored on startup.
    pub active_project_id: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            cli_path_override: None,
            node_bin_dir_override: None,
            allow_npx_fallback: true,
            open_browser_on_preview: false,
            close_to_tray: true,
            active_project_id: None,
        }
    }
}

/// Root document written to `<app_config_dir>/config.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersistedConfig {
    pub schema_version: u32,
    pub settings: AppSettings,
    pub projects: Vec<Project>,
}

impl Default for PersistedConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            settings: AppSettings::default(),
            projects: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Environment & CLI discovery
// ---------------------------------------------------------------------------

/// Where the effective PATH came from.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PathSource {
    /// Queried from the user's login shell (macOS / Linux).
    #[cfg_attr(windows, allow(dead_code))]
    LoginShell,
    /// Read from the user + system environment in the registry (Windows).
    #[cfg_attr(not(windows), allow(dead_code))]
    Registry,
    /// The shell query failed; only the inherited PATH plus well-known dirs is used.
    Inherited,
}

/// How the `hyperframes` CLI is launched.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CliLaunchKind {
    /// Run the `hyperframes` executable directly.
    Direct,
    /// Run through `npx --yes hyperframes@latest`.
    Npx,
}

/// Why this particular CLI was picked.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CliSource {
    Override,
    Path,
    NpxFallback,
}

/// A resolved, ready-to-spawn CLI invocation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliResolution {
    pub kind: CliLaunchKind,
    pub source: CliSource,
    /// Absolute path of the program to execute.
    pub program: String,
    /// Arguments placed before the HyperFrames subcommand (e.g. `--yes hyperframes@latest`).
    pub prefix_args: Vec<String>,
}

/// Snapshot of the resolved environment, shown in Settings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentInfo {
    pub platform: String,
    pub path_source: PathSource,
    /// Effective PATH entries used for spawned processes, in order.
    pub path_entries: Vec<String>,
    pub node_path: Option<String>,
    pub cli: Option<CliResolution>,
    /// Error message when the CLI could not be resolved.
    pub cli_error: Option<String>,
}

/// Result of the Settings "Test CLI" action.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliTestResult {
    pub ok: bool,
    pub cli: Option<CliResolution>,
    pub version: Option<String>,
    pub node_path: Option<String>,
    pub node_version: Option<String>,
    /// Non-fatal problems (e.g. a Node.js version older than the CLI requires).
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub duration_ms: u64,
}

// ---------------------------------------------------------------------------
// Managed processes
// ---------------------------------------------------------------------------

/// The HyperFrames subcommands managed by the app.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum ProcessKind {
    Preview,
    Check,
    Render,
}

impl ProcessKind {
    pub fn label(self) -> &'static str {
        match self {
            ProcessKind::Preview => "preview",
            ProcessKind::Check => "check",
            ProcessKind::Render => "render",
        }
    }
}

/// Lifecycle state of one managed process slot (project + kind).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProcessStatus {
    Idle,
    Starting,
    Running,
    Stopping,
    Error,
}

impl ProcessStatus {
    /// Whether a process is alive (or about to be) in this slot.
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            ProcessStatus::Starting | ProcessStatus::Running | ProcessStatus::Stopping
        )
    }
}

/// Origin of a log line.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LogStream {
    Stdout,
    Stderr,
    /// Messages written by the app itself (command line, exit code, ...).
    System,
}

/// One line of process output, ANSI-stripped. Emitted in batches on `process-log`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    /// Monotonic sequence number across the whole app (stable React key, merge order).
    pub seq: u64,
    pub project_id: String,
    pub kind: ProcessKind,
    pub stream: LogStream,
    pub text: String,
    /// UNIX time in milliseconds.
    pub ts: u64,
    /// The line ended with a bare `\r` (progress bar): the next line on the same
    /// stream replaces it.
    pub transient: bool,
}

/// Final result of a finished run.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RunResult {
    Success,
    Failure,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunOutcome {
    pub result: RunResult,
    pub exit_code: Option<i32>,
    pub finished_at: u64,
    pub duration_ms: u64,
    /// Render only: the output file written on success.
    pub output_path: Option<String>,
}

/// State of one process slot. Emitted on `process-status` whenever it changes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessSnapshot {
    pub project_id: String,
    pub kind: ProcessKind,
    pub status: ProcessStatus,
    pub pid: Option<u32>,
    /// Preview only: the detected local Studio URL.
    pub url: Option<String>,
    pub started_at: Option<u64>,
    /// Human-readable command line of the current / last run.
    pub command: Option<String>,
    /// Error description when `status` is `error`.
    pub message: Option<String>,
    pub last_outcome: Option<RunOutcome>,
    /// Render only: overall progress 0-100 from the CLI's `@hf-progress` lines.
    pub progress: Option<f32>,
    /// Render only: current stage label, when the CLI reports one.
    pub stage: Option<String>,
    /// Render only: the output file of the current run.
    pub output_path: Option<String>,
}

impl ProcessSnapshot {
    pub fn idle(project_id: &str, kind: ProcessKind) -> Self {
        Self {
            project_id: project_id.to_string(),
            kind,
            status: ProcessStatus::Idle,
            pid: None,
            url: None,
            started_at: None,
            command: None,
            message: None,
            last_outcome: None,
            progress: None,
            stage: None,
            output_path: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Render options
// ---------------------------------------------------------------------------

/// `hyperframes render --quality` values.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RenderQuality {
    Draft,
    Looks,
    Delivery,
}

/// `hyperframes render --format` values exposed in the UI.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RenderFormat {
    Mp4,
    Webm,
    Mov,
    Gif,
}

impl RenderQuality {
    pub fn as_arg(self) -> &'static str {
        match self {
            RenderQuality::Draft => "draft",
            RenderQuality::Looks => "looks",
            RenderQuality::Delivery => "delivery",
        }
    }
}

impl RenderFormat {
    pub fn as_arg(self) -> &'static str {
        match self {
            RenderFormat::Mp4 => "mp4",
            RenderFormat::Webm => "webm",
            RenderFormat::Mov => "mov",
            RenderFormat::Gif => "gif",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderOptions {
    pub quality: RenderQuality,
    pub format: RenderFormat,
}

// ---------------------------------------------------------------------------
// Orphan processes
// ---------------------------------------------------------------------------

/// What an unmanaged `hyperframes` process is doing.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OrphanRole {
    Preview,
    Check,
    Render,
    /// `warmCheck.js`: keeps a Chrome warm between checks; exits by itself when idle.
    WarmCheck,
    /// Short-lived background workers (update / skills checks).
    Helper,
    /// A headless Chrome from HyperFrames' cache whose owner is gone.
    Browser,
    Other,
}

/// An unmanaged process tree whose root runs HyperFrames.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanProcess {
    pub pid: u32,
    /// Process start time (seconds since the epoch): identifies the PID safely.
    pub start_time: u64,
    pub role: OrphanRole,
    /// HyperFrames subcommand (`preview`, `check`, ...), when found.
    pub subcommand: Option<String>,
    /// Command line, truncated.
    pub command: String,
    pub cwd: Option<String>,
    /// Preview only: port from `--port`.
    pub port: Option<u16>,
    /// Preview only: Studio URL derived from the port and working directory.
    pub url: Option<String>,
    /// Registered project whose folder is the working directory.
    pub project_id: Option<String>,
    /// Processes in the tree (root included).
    pub process_count: usize,
    pub memory_bytes: u64,
    /// Helpers that terminate on their own (warm check, background workers).
    pub auto_exits: bool,
}

/// Identifies an orphan to kill; re-validated against a fresh scan.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanTarget {
    pub pid: u32,
    pub start_time: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanKillFailure {
    pub pid: u32,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanKillReport {
    pub killed: Vec<u32>,
    pub failed: Vec<OrphanKillFailure>,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// New projects (`hyperframes init`)
// ---------------------------------------------------------------------------

/// Everything `create_project` needs to scaffold a project with `hyperframes init`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectRequest {
    /// Existing folder the project folder is created in.
    pub parent_dir: String,
    /// Project and folder name.
    pub name: String,
    /// `--resolution` preset (landscape, portrait, square, …-4k, …-1440p).
    /// `None` = the CLI's default: a video's own shape, else the template's.
    pub resolution: Option<String>,
    /// `--example`; `None` or "blank" = the CLI's blank starter (works offline).
    pub example: Option<String>,
    /// Absolute path of a video (`--video`) or audio file (`--audio`) to start
    /// from. Excludes `example`.
    #[serde(default)]
    pub media: Option<String>,
    /// Transcribe the media's speech with whisper (otherwise `--skip-transcribe`).
    #[serde(default)]
    pub transcribe: bool,
    /// `--language` for the transcription (`en`, `es`, …); `None` = detect.
    #[serde(default)]
    pub language: Option<String>,
    /// `--tailwind`.
    pub tailwind: bool,
    /// Let init install the HyperFrames AI skills globally (otherwise `--skip-skills`).
    pub install_skills: bool,
}

/// What a path dropped on the window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DroppedKind {
    /// A folder with `index.html` or `hyperframes.json`.
    Project,
    /// An empty folder (OS junk files aside): a project can be created in it.
    EmptyFolder,
    /// Any other folder: a project can be created inside it.
    Folder,
    /// A video `init --video` accepts.
    Video,
    /// An audio file `init --audio` accepts.
    Audio,
    Other,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DroppedItem {
    pub path: String,
    /// Last path component.
    pub name: String,
    /// Containing folder.
    pub parent: Option<String>,
    pub kind: DroppedKind,
}

/// One line of `hyperframes doctor --json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheck {
    pub name: String,
    pub ok: bool,
    #[serde(default)]
    pub detail: String,
    /// How to fix it: a command, a URL or a sentence.
    #[serde(default)]
    pub hint: Option<String>,
    /// Not needed to preview, check or render.
    #[serde(default)]
    pub optional: bool,
}

/// Result of the system check.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    /// Every required check passed.
    pub ok: bool,
    pub platform: String,
    pub arch: String,
    pub checks: Vec<DoctorCheck>,
    pub duration_ms: u64,
}

/// Where a project can be opened ("Open with…").
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTarget {
    /// Stable id passed back to `open_project_in`.
    pub id: String,
    pub label: String,
    pub kind: OpenTargetKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenTargetKind {
    Files,
    Editor,
    Terminal,
    Agent,
}

/// Current UNIX time in milliseconds (0 if the clock is before the epoch).
pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}
