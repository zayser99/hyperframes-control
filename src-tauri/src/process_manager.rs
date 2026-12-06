//! Managed lifecycle of `hyperframes preview | check | render` processes.
//!
//! One slot exists per (project, kind). Each run:
//!
//! 1. is spawned in its own process group (Unix) or Job Object (Windows),
//! 2. streams stdout/stderr line by line (ANSI-stripped, `\r` progress aware) to
//!    the frontend in batches on the `process-log` event,
//! 3. reports state changes on the `process-status` event,
//! 4. is terminated as a whole tree on stop, restart and app exit.

use crate::env_resolver;
use crate::models::{
    AppError, AppResult, CliResolution, LogLine, LogStream, ProcessKind, ProcessSnapshot,
    ProcessStatus, Project, RunOutcome, RunResult, now_millis,
};
use crate::process_tree::{self, KillTarget};
use regex::Regex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tauri_plugin_opener::OpenerExt;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::{mpsc, watch};

pub const EVENT_PROCESS_LOG: &str = "process-log";
pub const EVENT_PROCESS_STATUS: &str = "process-status";

/// Default port of `hyperframes preview` (see `hyperframes preview --help`).
pub const DEFAULT_PREVIEW_PORT: u16 = 3002;

const LOG_CHANNEL_CAPACITY: usize = 4096;
const LOG_FLUSH_INTERVAL: Duration = Duration::from_millis(60);
const LOG_BATCH_MAX: usize = 500;
const MAX_LINE_BYTES: usize = 16 * 1024;
/// Time given to a process tree to exit after SIGTERM before SIGKILL.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// Max time to wait for output readers after the root process exited (descendants
/// may keep the pipes open).
const READER_DRAIN_TIMEOUT: Duration = Duration::from_millis(1500);

static ANSI_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]|[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]",
    )
    .ok()
});

/// Local preview URLs: localhost, 127.0.0.1, 0.0.0.0 or [::1] with a port.
static URL_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"https?://(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]):\d{2,5}[^\s'"<>)\]]*"#).ok()
});

/// Removes ANSI escape sequences and stray control characters.
pub fn strip_ansi(text: &str) -> String {
    match ANSI_RE.as_ref() {
        Some(re) => re.replace_all(text, "").into_owned(),
        None => text.to_string(),
    }
}

/// Finds a local preview URL in a (stripped) line, normalizing `0.0.0.0`.
pub fn detect_local_url(line: &str) -> Option<String> {
    let found = URL_RE.as_ref()?.find(line)?.as_str();
    let trimmed = found.trim_end_matches(['.', ',', ';', ':']);
    Some(trimmed.replacen("://0.0.0.0:", "://localhost:", 1))
}

/// `hyperframes preview` arguments. `--foreground` is required: without a TTY the
/// CLI otherwise detaches into a background server that the app could not manage.
/// The app opens the browser itself once the URL is detected, hence `--no-open`.
pub fn preview_args(port: u16) -> Vec<String> {
    vec![
        "preview".into(),
        "--foreground".into(),
        "--no-open".into(),
        "--port".into(),
        port.to_string(),
    ]
}

// ---------------------------------------------------------------------------
// Event sink
// ---------------------------------------------------------------------------

/// Where the manager reports to. Decoupled from Tauri so the manager can be
/// exercised in tests and so other consumers (the tray) can observe changes.
pub trait ProcessEvents: Send + Sync + 'static {
    fn status_changed(&self, snapshot: &ProcessSnapshot);
    fn log_batch(&self, lines: &[LogLine]);
    fn open_url(&self, url: &str);
}

/// Production sink: Tauri events + the opener plugin.
pub struct TauriProcessEvents {
    app: AppHandle,
}

impl TauriProcessEvents {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl ProcessEvents for TauriProcessEvents {
    fn status_changed(&self, snapshot: &ProcessSnapshot) {
        if let Err(err) = self.app.emit(EVENT_PROCESS_STATUS, snapshot) {
            eprintln!("[process] failed to emit status: {err}");
        }
        // Deferred: this runs inside the manager's lock, which the tray reads.
        crate::tray::request_refresh(&self.app);
    }

    fn log_batch(&self, lines: &[LogLine]) {
        if let Err(err) = self.app.emit(EVENT_PROCESS_LOG, lines) {
            eprintln!("[process] failed to emit logs: {err}");
        }
    }

    fn open_url(&self, url: &str) {
        if let Err(err) = self.app.opener().open_url(url, None::<&str>) {
            eprintln!("[process] failed to open {url}: {err}");
        }
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SlotKey {
    project_id: String,
    kind: ProcessKind,
}

struct ActiveRun {
    run_id: u64,
    pid: u32,
    stop_requested: bool,
    open_url_on_detect: bool,
    output_path: Option<String>,
    started: Instant,
    exited: watch::Receiver<bool>,
    #[cfg(windows)]
    job: Option<Arc<process_tree::JobObject>>,
}

impl ActiveRun {
    fn kill_target(&self) -> KillTarget {
        KillTarget {
            root_pid: self.pid,
            // Spawned with `process_group(0)`: the PID is the group id.
            process_group: if cfg!(unix) { Some(self.pid) } else { None },
            #[cfg(windows)]
            job: self.job.clone(),
        }
    }
}

struct Slot {
    snapshot: ProcessSnapshot,
    run: Option<ActiveRun>,
}

struct Inner {
    events: Arc<dyn ProcessEvents>,
    slots: Mutex<HashMap<SlotKey, Slot>>,
    log_tx: mpsc::Sender<LogLine>,
    next_run_id: AtomicU64,
    next_seq: AtomicU64,
    shutdown_started: AtomicBool,
    shutdown_complete: AtomicBool,
}

/// Parameters of a new run, prepared by the command layer.
pub struct StartRequest {
    pub project: Project,
    pub kind: ProcessKind,
    pub args: Vec<String>,
    pub cli: CliResolution,
    pub path_entries: Vec<PathBuf>,
    pub open_url_on_detect: bool,
    /// Render only: the file passed with `-o`.
    pub output_path: Option<String>,
}

/// Cheap-to-clone handle managed as Tauri state.
#[derive(Clone)]
pub struct ProcessManager {
    inner: Arc<Inner>,
}

impl ProcessManager {
    /// Creates the manager and starts the log batching task.
    pub fn new(events: Arc<dyn ProcessEvents>) -> Self {
        let (log_tx, log_rx) = mpsc::channel(LOG_CHANNEL_CAPACITY);
        tauri::async_runtime::spawn(flush_logs(events.clone(), log_rx));
        Self {
            inner: Arc::new(Inner {
                events,
                slots: Mutex::new(HashMap::new()),
                log_tx,
                next_run_id: AtomicU64::new(1),
                next_seq: AtomicU64::new(1),
                shutdown_started: AtomicBool::new(false),
                shutdown_complete: AtomicBool::new(false),
            }),
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<SlotKey, Slot>> {
        // The map only holds plain data; recover it if a panic poisoned the lock.
        self.inner
            .slots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit_status(&self, snapshot: &ProcessSnapshot) {
        self.inner.events.status_changed(snapshot);
    }

    async fn log(&self, project_id: &str, kind: ProcessKind, stream: LogStream, text: String) {
        let line = LogLine {
            seq: self.inner.next_seq.fetch_add(1, Ordering::Relaxed),
            project_id: project_id.to_string(),
            kind,
            stream,
            text,
            ts: now_millis(),
            transient: false,
        };
        let _ = self.inner.log_tx.send(line).await;
    }

    // -- Queries -------------------------------------------------------------

    pub fn snapshots(&self) -> Vec<ProcessSnapshot> {
        self.slots().values().map(|slot| slot.snapshot.clone()).collect()
    }

    pub fn snapshot(&self, project_id: &str, kind: ProcessKind) -> ProcessSnapshot {
        let key = SlotKey {
            project_id: project_id.to_string(),
            kind,
        };
        self.slots()
            .get(&key)
            .map(|slot| slot.snapshot.clone())
            .unwrap_or_else(|| ProcessSnapshot::idle(project_id, kind))
    }

    /// PIDs of every live managed root process (used by the orphan scanner).
    pub fn managed_pids(&self) -> Vec<u32> {
        self.slots()
            .values()
            .filter_map(|slot| slot.run.as_ref().map(|run| run.pid))
            .collect()
    }

    pub fn has_active(&self) -> bool {
        self.slots().values().any(|slot| slot.run.is_some())
    }

    // -- Start ---------------------------------------------------------------

    pub async fn start(&self, request: StartRequest) -> AppResult<ProcessSnapshot> {
        if self.inner.shutdown_started.load(Ordering::SeqCst) {
            return Err(AppError::InvalidState("the app is shutting down".into()));
        }
        let project_id = request.project.id.clone();
        let kind = request.kind;
        let key = SlotKey {
            project_id: project_id.clone(),
            kind,
        };
        let command_line = display_command(&request.cli, &request.args);

        // Reserve the slot so concurrent starts are rejected.
        {
            let mut slots = self.slots();
            let slot = slots.entry(key.clone()).or_insert_with(|| Slot {
                snapshot: ProcessSnapshot::idle(&project_id, kind),
                run: None,
            });
            if slot.snapshot.status.is_busy() {
                return Err(AppError::InvalidState(format!(
                    "{} is already running for this project",
                    kind.label()
                )));
            }
            slot.snapshot.status = ProcessStatus::Starting;
            slot.snapshot.message = None;
            slot.snapshot.url = None;
            slot.snapshot.pid = None;
            slot.snapshot.command = Some(command_line.clone());
            slot.snapshot.started_at = Some(now_millis());
            slot.snapshot.output_path = request.output_path.clone();
            slot.snapshot.progress = (kind == ProcessKind::Render).then_some(0.0);
            slot.snapshot.stage = None;
            self.emit_status(&slot.snapshot);
        }

        self.log(&project_id, kind, LogStream::System, format!("$ {command_line}"))
            .await;

        let spawned = self.spawn_child(&request);
        let (mut child, pid) = match spawned {
            Ok(spawned) => spawned,
            Err(err) => {
                let message = err.to_string();
                self.fail_slot(&key, message.clone());
                self.log(&project_id, kind, LogStream::System, format!("Failed to start: {message}"))
                    .await;
                return Err(err);
            }
        };

        #[cfg(windows)]
        let job = match process_tree::JobObject::new_kill_on_close() {
            Ok(job) => match child.raw_handle() {
                Some(handle) => match job.assign(handle as _) {
                    Ok(()) => Some(Arc::new(job)),
                    Err(err) => {
                        eprintln!("[process] could not assign job object: {err}");
                        None
                    }
                },
                None => None,
            },
            Err(err) => {
                eprintln!("[process] could not create job object: {err}");
                None
            }
        };

        let run_id = self.inner.next_run_id.fetch_add(1, Ordering::Relaxed);
        let (exited_tx, exited_rx) = watch::channel(false);
        let snapshot = {
            let mut slots = self.slots();
            let Some(slot) = slots.get_mut(&key) else {
                return Err(AppError::InvalidState("process slot disappeared".into()));
            };
            slot.run = Some(ActiveRun {
                run_id,
                pid,
                stop_requested: false,
                open_url_on_detect: request.open_url_on_detect,
                output_path: request.output_path.clone(),
                started: Instant::now(),
                exited: exited_rx,
                #[cfg(windows)]
                job,
            });
            slot.snapshot.pid = Some(pid);
            // A preview is "running" once its URL shows up; others run right away.
            slot.snapshot.status = match kind {
                ProcessKind::Preview => ProcessStatus::Starting,
                _ => ProcessStatus::Running,
            };
            self.emit_status(&slot.snapshot);
            slot.snapshot.clone()
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stdout_task = stdout.map(|out| {
            tauri::async_runtime::spawn(read_stream(
                self.clone(),
                key.clone(),
                run_id,
                LogStream::Stdout,
                out,
            ))
        });
        let stderr_task = stderr.map(|err| {
            tauri::async_runtime::spawn(read_stream(
                self.clone(),
                key.clone(),
                run_id,
                LogStream::Stderr,
                err,
            ))
        });

        let manager = self.clone();
        tauri::async_runtime::spawn(async move {
            let status = child.wait().await;
            let _ = exited_tx.send(true);

            // Collect the readers' summaries, without hanging on pipes that
            // orphaned descendants may still hold open.
            let mut summaries = Vec::with_capacity(2);
            for task in [stderr_task, stdout_task].into_iter().flatten() {
                let mut task = task;
                match tokio::time::timeout(READER_DRAIN_TIMEOUT, &mut task).await {
                    Ok(Ok(summary)) => summaries.push(summary),
                    _ => task.abort(),
                }
            }
            // Prefer an explicit error line (`✗ ...`, `Error: ...`), stderr first.
            let reason = summaries
                .iter()
                .find_map(|s| s.error_line.clone())
                .or_else(|| summaries.iter().find_map(|s| s.last_line.clone()));
            manager.finish_run(key, run_id, status, reason).await;
        });

        Ok(snapshot)
    }

    fn spawn_child(&self, request: &StartRequest) -> AppResult<(tokio::process::Child, u32)> {
        let dir = PathBuf::from(&request.project.path);
        if !dir.is_dir() {
            return Err(AppError::InvalidPath(format!(
                "project folder not found: {}",
                request.project.path
            )));
        }
        let mut cmd = env_resolver::cli_command(&request.cli, &request.args, &request.path_entries)?;
        cmd.current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Plain output: the console strips ANSI anyway.
            .env("NO_COLOR", "1")
            .env("FORCE_COLOR", "0")
            .kill_on_drop(false);
        #[cfg(unix)]
        {
            // New process group: the whole tree can be signalled via -pgid.
            cmd.process_group(0);
        }

        let child = cmd
            .spawn()
            .map_err(|err| AppError::Process(format!("failed to spawn {}: {err}", request.cli.program)))?;
        let pid = child
            .id()
            .ok_or_else(|| AppError::Process("the process exited immediately".into()))?;
        Ok((child, pid))
    }

    fn fail_slot(&self, key: &SlotKey, message: String) {
        let mut slots = self.slots();
        if let Some(slot) = slots.get_mut(key) {
            slot.run = None;
            slot.snapshot.status = ProcessStatus::Error;
            slot.snapshot.pid = None;
            slot.snapshot.progress = None;
            slot.snapshot.stage = None;
            slot.snapshot.output_path = None;
            slot.snapshot.message = Some(message);
            self.emit_status(&slot.snapshot);
        }
    }

    // -- Output callbacks ------------------------------------------------------

    fn on_url_detected(&self, key: &SlotKey, run_id: u64, url: String) {
        let mut open_now = None;
        {
            let mut slots = self.slots();
            let Some(slot) = slots.get_mut(key) else { return };
            let Some(run) = slot.run.as_mut() else { return };
            if run.run_id != run_id || run.stop_requested {
                return;
            }
            // Prefer the Studio URL (`/#project/<name>`) over the bare server URL.
            let upgrade = match &slot.snapshot.url {
                None => true,
                Some(current) => !current.contains("#project/") && url.contains("#project/"),
            };
            if !upgrade && slot.snapshot.status == ProcessStatus::Running {
                return;
            }
            if upgrade {
                slot.snapshot.url = Some(url.clone());
            }
            slot.snapshot.status = ProcessStatus::Running;
            if run.open_url_on_detect {
                run.open_url_on_detect = false;
                open_now = slot.snapshot.url.clone();
            }
            self.emit_status(&slot.snapshot);
        }
        if let Some(url) = open_now {
            self.inner.events.open_url(&url);
        }
    }

    fn on_progress(&self, key: &SlotKey, run_id: u64, progress: RenderProgress) {
        let mut slots = self.slots();
        let Some(slot) = slots.get_mut(key) else { return };
        let Some(run) = slot.run.as_ref() else { return };
        if run.run_id != run_id || run.stop_requested {
            return;
        }
        let pct = progress.pct.clamp(0.0, 100.0);
        let pct_changed = slot
            .snapshot
            .progress
            .is_none_or(|current| (current - pct).abs() >= 0.5);
        let stage_changed = progress.stage.is_some() && progress.stage != slot.snapshot.stage;
        if !pct_changed && !stage_changed {
            return;
        }
        slot.snapshot.progress = Some(pct);
        if progress.stage.is_some() {
            slot.snapshot.stage = progress.stage;
        }
        self.emit_status(&slot.snapshot);
    }

    async fn finish_run(
        &self,
        key: SlotKey,
        run_id: u64,
        status: std::io::Result<std::process::ExitStatus>,
        last_line: Option<String>,
    ) {
        let (exit_code, exit_description) = describe_exit(&status);
        let cleanup_target;
        let summary;
        {
            let mut slots = self.slots();
            let Some(slot) = slots.get_mut(&key) else { return };
            let Some(run) = slot.run.take_if(|run| run.run_id == run_id) else { return };


            let success = status.as_ref().is_ok_and(|s| s.success());
            let result = if run.stop_requested {
                RunResult::Cancelled
            } else if success {
                RunResult::Success
            } else {
                RunResult::Failure
            };
            let duration_ms = run.started.elapsed().as_millis() as u64;
            cleanup_target = run.kill_target();

            slot.snapshot.pid = None;
            slot.snapshot.url = None;
            slot.snapshot.progress = None;
            slot.snapshot.stage = None;
            slot.snapshot.output_path = None;
            slot.snapshot.last_outcome = Some(RunOutcome {
                result,
                exit_code,
                finished_at: now_millis(),
                duration_ms,
                output_path: if result == RunResult::Success {
                    run.output_path.clone()
                } else {
                    None
                },
            });
            // A failed preview or render is an error state; a failed check is a
            // validation result (shown as a Fail badge), not an app error.
            let is_error = result == RunResult::Failure && key.kind != ProcessKind::Check;
            if is_error {
                slot.snapshot.status = ProcessStatus::Error;
                slot.snapshot.message = Some(match &last_line {
                    Some(line) => format!("{exit_description}: {line}"),
                    None => exit_description.clone(),
                });
            } else {
                slot.snapshot.status = ProcessStatus::Idle;
                slot.snapshot.message = None;
            }
            self.emit_status(&slot.snapshot);
            summary = format!(
                "{} {exit_description} after {}",
                match result {
                    RunResult::Success => "✓ Finished:",
                    RunResult::Failure => "✗ Failed:",
                    RunResult::Cancelled => "■ Stopped:",
                },
                format_duration(duration_ms)
            );
        }

        self.log(&key.project_id, key.kind, LogStream::System, summary)
            .await;

        // The root is gone; make sure nothing it left behind keeps running
        // (no-op when the tree already exited). On Windows, dropping the run also
        // closes the Job Object, which kills any remaining member.
        let tree_alive = tokio::task::spawn_blocking({
            let pid = cleanup_target.root_pid;
            move || group_has_members(pid)
        })
        .await
        .unwrap_or(false);
        if tree_alive {
            process_tree::terminate_tree(cleanup_target, Duration::from_secs(2), None).await;
        }
    }

    // -- Stop ----------------------------------------------------------------

    /// Stops a slot's process tree. Idempotent: stopping an idle slot is a no-op.
    pub async fn stop(&self, project_id: &str, kind: ProcessKind) -> AppResult<ProcessSnapshot> {
        let key = SlotKey {
            project_id: project_id.to_string(),
            kind,
        };
        let (target, mut exited, first_request) = {
            let mut slots = self.slots();
            let Some(slot) = slots.get_mut(&key) else {
                return Ok(ProcessSnapshot::idle(project_id, kind));
            };
            let Some(run) = slot.run.as_mut() else {
                return Ok(slot.snapshot.clone());
            };
            let first_request = !run.stop_requested;
            run.stop_requested = true;
            slot.snapshot.status = ProcessStatus::Stopping;
            self.emit_status(&slot.snapshot);
            (run.kill_target(), run.exited.clone(), first_request)
        };

        if first_request {
            self.log(project_id, kind, LogStream::System, "Stopping process tree…".into())
                .await;
            let report = process_tree::terminate_tree(target, STOP_GRACE, Some(exited.clone())).await;
            if !report.graceful {
                let text = if report.survivors.is_empty() {
                    "Process tree did not exit in time; it was force-killed.".to_string()
                } else {
                    format!("Some processes survived termination: {:?}", report.survivors)
                };
                self.log(project_id, kind, LogStream::System, text).await;
            }
        }

        // Wait for the waiter task to reap the root.
        let _ = tokio::time::timeout(Duration::from_secs(3), exited.wait_for(|done| *done)).await;
        Ok(self.snapshot(project_id, kind))
    }

    /// Stops every managed process concurrently.
    pub async fn stop_all(&self) {
        let keys: Vec<SlotKey> = self
            .slots()
            .iter()
            .filter(|(_, slot)| slot.run.is_some())
            .map(|(key, _)| key.clone())
            .collect();
        let mut tasks = tokio::task::JoinSet::new();
        for key in keys {
            let manager = self.clone();
            tasks.spawn(async move {
                let _ = manager.stop(&key.project_id, key.kind).await;
            });
        }
        while tasks.join_next().await.is_some() {}
    }

    /// Hard-kills every managed tree without waiting (last-resort exit hook).
    pub fn kill_all_now(&self) {
        let targets: Vec<KillTarget> = self
            .slots()
            .values()
            .filter_map(|slot| slot.run.as_ref().map(ActiveRun::kill_target))
            .collect();
        for target in targets {
            process_tree::kill_now(&target);
        }
    }

    // -- App shutdown coordination ---------------------------------------------

    /// Returns `true` the first time it is called (the caller runs the cleanup).
    pub fn begin_shutdown(&self) -> bool {
        !self.inner.shutdown_started.swap(true, Ordering::SeqCst)
    }

    pub fn mark_shutdown_complete(&self) {
        self.inner.shutdown_complete.store(true, Ordering::SeqCst);
    }

    pub fn is_shutdown_complete(&self) -> bool {
        self.inner.shutdown_complete.load(Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------------------
// Output reading
// ---------------------------------------------------------------------------

/// Splits a byte stream into lines on `\n`, `\r\n` and bare `\r`.
/// A segment ended by a bare `\r` is marked transient (progress-bar redraw).
#[derive(Default)]
struct LineSplitter {
    buf: Vec<u8>,
    pending_cr: bool,
}

impl LineSplitter {
    fn push(&mut self, chunk: &[u8], out: &mut Vec<(String, bool)>) {
        for &byte in chunk {
            if self.pending_cr {
                self.pending_cr = false;
                if byte == b'\n' {
                    self.take(out, false);
                    continue;
                }
                self.take(out, true);
            }
            match byte {
                b'\n' => self.take(out, false),
                b'\r' => self.pending_cr = true,
                _ => {
                    self.buf.push(byte);
                    if self.buf.len() >= MAX_LINE_BYTES {
                        self.take(out, false);
                    }
                }
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<(String, bool)>) {
        if self.pending_cr || !self.buf.is_empty() {
            self.pending_cr = false;
            self.take(out, false);
        }
    }

    fn take(&mut self, out: &mut Vec<(String, bool)>, transient: bool) {
        let text = String::from_utf8_lossy(&self.buf).into_owned();
        self.buf.clear();
        out.push((text, transient));
    }
}

/// What a stream reader remembers for the final status message.
#[derive(Debug, Default)]
struct ReaderSummary {
    last_line: Option<String>,
    /// First line that looks like an error report (`✗ ...`, `Error: ...`).
    error_line: Option<String>,
}

fn is_error_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with('✗')
        || line.starts_with("Error")
        || line.starts_with("error:")
        || line.starts_with("ERR!")
}

/// Reads one output stream until EOF.
async fn read_stream<R: AsyncRead + Unpin>(
    manager: ProcessManager,
    key: SlotKey,
    run_id: u64,
    stream: LogStream,
    mut reader: R,
) -> ReaderSummary {
    let mut splitter = LineSplitter::default();
    let mut chunk = vec![0u8; 8192];
    let mut pending: Vec<(String, bool)> = Vec::new();
    let mut summary = ReaderSummary::default();
    let detect_urls = key.kind == ProcessKind::Preview;
    let parse_progress = key.kind == ProcessKind::Render;

    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => {
                splitter.finish(&mut pending);
                0
            }
            Ok(n) => {
                splitter.push(&chunk[..n], &mut pending);
                n
            }
        };

        for (raw, transient) in pending.drain(..) {
            let text = strip_ansi(&raw);
            let trimmed = text.trim_end();
            if transient && trimmed.trim().is_empty() {
                continue;
            }
            if !trimmed.trim().is_empty() {
                let clean = trimmed.trim().to_string();
                // Keep the first error: later ones are usually consequences.
                if summary.error_line.is_none() && is_error_line(&clean) {
                    summary.error_line = Some(clean.trim_start_matches('✗').trim().to_string());
                }
                summary.last_line = Some(clean);
            }
            if detect_urls {
                if let Some(url) = detect_local_url(trimmed) {
                    manager.on_url_detected(&key, run_id, url);
                }
            }
            if parse_progress {
                // Machine-readable progress: drives the progress bar, not the log.
                if let Some(progress) = parse_render_progress(trimmed) {
                    manager.on_progress(&key, run_id, progress);
                    continue;
                }
            }
            let line = LogLine {
                seq: manager.inner.next_seq.fetch_add(1, Ordering::Relaxed),
                project_id: key.project_id.clone(),
                kind: key.kind,
                stream,
                text: trimmed.to_string(),
                ts: now_millis(),
                transient,
            };
            if manager.inner.log_tx.send(line).await.is_err() {
                return summary;
            }
        }

        if read == 0 {
            return summary;
        }
    }
}

/// Batches log lines and emits them on `process-log` at most every 60 ms.
async fn flush_logs(events: Arc<dyn ProcessEvents>, mut rx: mpsc::Receiver<LogLine>) {
    let mut batch: Vec<LogLine> = Vec::with_capacity(LOG_BATCH_MAX);
    while let Some(first) = rx.recv().await {
        batch.push(first);
        let deadline = tokio::time::Instant::now() + LOG_FLUSH_INTERVAL;
        while batch.len() < LOG_BATCH_MAX {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(line)) => batch.push(line),
                Ok(None) | Err(_) => break,
            }
        }
        events.log_batch(&batch);
        batch.clear();
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Parsed `@hf-progress {...}` line printed by `hyperframes render` without a TTY.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderProgress {
    pub pct: f32,
    pub stage: Option<String>,
}

const PROGRESS_PREFIX: &str = "@hf-progress ";

pub fn parse_render_progress(line: &str) -> Option<RenderProgress> {
    let json = line.trim_start().strip_prefix(PROGRESS_PREFIX)?;
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let pct = value.get("pct")?.as_f64()? as f32;
    // The CLI reports a stage `code` (`compile`, `extract_video`, `capture`,
    // `assemble`, ...) plus optional `done` / `total` counters.
    let stage = ["code", "label", "stage"]
        .iter()
        .find_map(|key| value.get(*key).and_then(|v| v.as_str()))
        .map(|code| {
            let mut label = humanize_code(code);
            if let (Some(done), Some(total)) = (
                value.get("done").and_then(|v| v.as_u64()),
                value.get("total").and_then(|v| v.as_u64()),
            ) {
                label.push_str(&format!(" {done}/{total}"));
            }
            label
        });
    Some(RenderProgress { pct, stage })
}

/// `extract_video` -> `Extract video`.
fn humanize_code(code: &str) -> String {
    let spaced = code.replace(['_', '-'], " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `hyperframes render` arguments with an explicit output path (needed to offer
/// "Reveal Output" afterwards).
pub fn render_args(options: &crate::models::RenderOptions, output: &str) -> Vec<String> {
    vec![
        "render".into(),
        "--quality".into(),
        options.quality.as_arg().into(),
        "--format".into(),
        options.format.as_arg().into(),
        "--output".into(),
        output.into(),
    ]
}

/// `<project>/renders/<folder>_<YYYY-MM-DD>_<HH-MM-SS>.<ext>` (local time), the
/// same naming the CLI uses for its default output.
pub fn default_render_output(project_dir: &str, extension: &str) -> PathBuf {
    let dir = PathBuf::from(project_dir);
    let folder = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "render".into());
    let safe: String = folder
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    dir.join("renders").join(format!("{safe}_{stamp}.{extension}"))
}

fn display_command(cli: &CliResolution, args: &[String]) -> String {
    let program = match cli.kind {
        crate::models::CliLaunchKind::Direct => "hyperframes".to_string(),
        crate::models::CliLaunchKind::Npx => format!("npx {}", cli.prefix_args.join(" ")),
    };
    std::iter::once(program)
        .chain(args.iter().map(|arg| {
            if arg.contains(' ') {
                format!("\"{arg}\"")
            } else {
                arg.clone()
            }
        }))
        .collect::<Vec<_>>()
        .join(" ")
}

fn describe_exit(status: &std::io::Result<std::process::ExitStatus>) -> (Option<i32>, String) {
    match status {
        Err(err) => (None, format!("wait failed ({err})")),
        Ok(status) => {
            if let Some(code) = status.code() {
                return (Some(code), format!("exit code {code}"));
            }
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(signal) = status.signal() {
                    return (None, format!("terminated by signal {signal}"));
                }
            }
            (None, "terminated".to_string())
        }
    }
}

fn format_duration(ms: u64) -> String {
    let secs = ms / 1000;
    if secs < 60 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}

/// Whether the process group led by `pgid` still has live members.
#[cfg(unix)]
fn group_has_members(pgid: u32) -> bool {
    if pgid <= 1 {
        return false;
    }
    // SAFETY: signal 0 only checks for existence; getpgrp is a plain syscall.
    unsafe { pgid as libc::pid_t != libc::getpgrp() && libc::killpg(pgid as libc::pid_t, 0) == 0 }
}

/// On Windows leftover members are killed when the Job Object is dropped.
#[cfg(windows)]
fn group_has_members(_pid: u32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(chunks: &[&[u8]]) -> Vec<(String, bool)> {
        let mut splitter = LineSplitter::default();
        let mut out = Vec::new();
        for chunk in chunks {
            splitter.push(chunk, &mut out);
        }
        splitter.finish(&mut out);
        out
    }

    #[test]
    fn splits_lines_and_progress_redraws() {
        assert_eq!(
            split(&[b"a\nb\r\nc"]),
            vec![("a".into(), false), ("b".into(), false), ("c".into(), false)]
        );
        // CRLF split across chunks is still one line ending.
        assert_eq!(split(&[b"x\r", b"\ny\n"]), vec![("x".into(), false), ("y".into(), false)]);
        // Bare CR marks a transient (overwritten) segment.
        assert_eq!(
            split(&[b"10%\r20%\rdone\n"]),
            vec![("10%".into(), true), ("20%".into(), true), ("done".into(), false)]
        );
    }

    #[test]
    fn strips_ansi_sequences() {
        assert_eq!(strip_ansi("\x1b[32m✓\x1b[0m ok\x1b[2K"), "✓ ok");
        assert_eq!(strip_ansi("\x1b]8;;https://x\x07link\x1b]8;;\x07"), "link");
    }

    #[test]
    fn detects_local_urls() {
        assert_eq!(
            detect_local_url("  Studio    http://localhost:3311/#project/hf-test").as_deref(),
            Some("http://localhost:3311/#project/hf-test")
        );
        assert_eq!(
            detect_local_url("listening on http://0.0.0.0:8080.").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(
            detect_local_url("Desktop → https://hyperframes.studio/studio/download?src=cli"),
            None
        );
    }

    // -- End-to-end (real CLI) ------------------------------------------------

    #[derive(Default)]
    struct RecordingEvents {
        statuses: Mutex<Vec<ProcessSnapshot>>,
        lines: Mutex<Vec<LogLine>>,
    }

    impl ProcessEvents for RecordingEvents {
        fn status_changed(&self, snapshot: &ProcessSnapshot) {
            if let Ok(mut statuses) = self.statuses.lock() {
                statuses.push(snapshot.clone());
            }
        }
        fn log_batch(&self, lines: &[LogLine]) {
            if let Ok(mut all) = self.lines.lock() {
                all.extend_from_slice(lines);
            }
        }
        fn open_url(&self, _url: &str) {}
    }

    fn port_of(url: &str) -> Option<u16> {
        url.split("://").nth(1)?.split(['/', '#']).next()?.rsplit(':').next()?.parse().ok()
    }

    fn http_status(port: u16) -> Option<u16> {
        use std::io::{Read, Write};
        use std::net::{TcpStream, ToSocketAddrs};
        for addr in ("localhost", port).to_socket_addrs().ok()? {
            if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                stream
                    .write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n")
                    .ok()?;
                let mut head = [0u8; 64];
                let n = stream.read(&mut head).ok()?;
                let text = String::from_utf8_lossy(&head[..n]);
                return text.split_whitespace().nth(1)?.parse().ok();
            }
        }
        None
    }

    fn port_open(port: u16) -> bool {
        use std::net::{TcpStream, ToSocketAddrs};
        ("localhost", port)
            .to_socket_addrs()
            .map(|addrs| {
                addrs
                    .into_iter()
                    .any(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok())
            })
            .unwrap_or(false)
    }

    async fn wait_for_url(manager: &ProcessManager, id: &str) -> ProcessSnapshot {
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            let snap = manager.snapshot(id, ProcessKind::Preview);
            match snap.status {
                ProcessStatus::Running if snap.url.is_some() => return snap,
                ProcessStatus::Error => panic!("preview failed: {:?}", snap.message),
                _ if Instant::now() > deadline => panic!("no URL detected: {snap:?}"),
                _ => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    }

    async fn wait_for_idle(manager: &ProcessManager, id: &str) -> ProcessSnapshot {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let snap = manager.snapshot(id, ProcessKind::Preview);
            if snap.status == ProcessStatus::Idle || Instant::now() > deadline {
                return snap;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Run with:
    /// `HF_TEST_PROJECT=/path/to/project cargo test -- --ignored --nocapture preview_lifecycle`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn preview_lifecycle_end_to_end() {
        use crate::env_resolver::EnvResolver;
        use crate::models::AppSettings;

        let dir = std::env::var("HF_TEST_PROJECT").expect("set HF_TEST_PROJECT");
        let events = Arc::new(RecordingEvents::default());
        let manager = ProcessManager::new(events.clone());
        let resolver = EnvResolver::new();
        let settings = AppSettings::default();
        let entries = resolver.effective_path(&settings).await;
        let cli = env_resolver::resolve_cli(&entries, &settings).expect("resolve cli");
        let request = |id: &str| StartRequest {
            project: Project {
                id: id.to_string(),
                name: "e2e".into(),
                path: dir.clone(),
                preferred_port: None,
                last_used_at: None,
                created_at: 0,
            },
            kind: ProcessKind::Preview,
            args: preview_args(3391),
            cli: cli.clone(),
            path_entries: entries.clone(),
            open_url_on_detect: false,
            output_path: None,
        };

        // 1. Start -> URL detected -> server answers.
        let started = Instant::now();
        manager.start(request("e2e")).await.expect("start");
        let snap = wait_for_url(&manager, "e2e").await;
        let url = snap.url.clone().unwrap_or_default();
        let port = port_of(&url).expect("port in url");
        println!("URL {url} detected after {:?}", started.elapsed());
        assert_eq!(http_status(port), Some(200), "server should answer 200");

        let pid = snap.pid.expect("pid");
        let tree = process_tree::snapshot_tree(pid);
        println!("process tree: {tree:?}");
        assert!(!tree.is_empty());

        // 2. A duplicate start is rejected while running.
        assert!(matches!(
            manager.start(request("e2e")).await,
            Err(AppError::InvalidState(_))
        ));

        // 3. Stop -> whole tree gone, port released, status idle + cancelled.
        let stop_started = Instant::now();
        manager.stop("e2e", ProcessKind::Preview).await.expect("stop");
        let idle = wait_for_idle(&manager, "e2e").await;
        println!("stopped in {:?}", stop_started.elapsed());
        assert_eq!(idle.status, ProcessStatus::Idle);
        assert_eq!(
            idle.last_outcome.as_ref().map(|o| o.result),
            Some(RunResult::Cancelled)
        );
        assert!(process_tree::alive(&tree).is_empty(), "leftover processes");
        assert!(!port_open(port), "port {port} still open");

        // 4. Exit-hook path: stop_all() tears down a running preview.
        manager.start(request("e2e-2")).await.expect("start 2");
        let snap2 = wait_for_url(&manager, "e2e-2").await;
        let tree2 = process_tree::snapshot_tree(snap2.pid.expect("pid 2"));
        assert!(manager.has_active());
        manager.stop_all().await;
        let _ = wait_for_idle(&manager, "e2e-2").await;
        assert!(!manager.has_active());
        assert!(process_tree::alive(&tree2).is_empty(), "leftovers after stop_all");

        // Logs were streamed and the URL line is among them.
        tokio::time::sleep(LOG_FLUSH_INTERVAL * 3).await;
        let lines = events.lines.lock().map(|l| l.clone()).unwrap_or_default();
        assert!(lines.iter().any(|l| l.text.contains("#project/")));
        println!("{} log lines streamed; first ones:", lines.len());
        for line in lines.iter().take(8) {
            println!("  [{:?}/{:?}] {}", line.kind, line.stream, line.text);
        }
        let statuses: Vec<_> = events
            .statuses
            .lock()
            .map(|s| s.iter().map(|x| format!("{}:{:?}", x.project_id, x.status)).collect())
            .unwrap_or_default();
        println!("status transitions: {statuses:?}");
    }

    async fn e2e_manager() -> (ProcessManager, Arc<RecordingEvents>, CliResolution, Vec<PathBuf>, String) {
        use crate::env_resolver::EnvResolver;
        use crate::models::AppSettings;
        let dir = std::env::var("HF_TEST_PROJECT").expect("set HF_TEST_PROJECT");
        let events = Arc::new(RecordingEvents::default());
        let manager = ProcessManager::new(events.clone());
        let settings = AppSettings::default();
        let entries = EnvResolver::new().effective_path(&settings).await;
        let cli = env_resolver::resolve_cli(&entries, &settings).expect("resolve cli");
        (manager, events, cli, entries, dir)
    }

    fn e2e_request(
        id: &str,
        kind: ProcessKind,
        args: Vec<String>,
        cli: &CliResolution,
        entries: &[PathBuf],
        dir: &str,
        output_path: Option<String>,
    ) -> StartRequest {
        StartRequest {
            project: Project {
                id: id.into(),
                name: id.into(),
                path: dir.into(),
                preferred_port: None,
                last_used_at: None,
                created_at: 0,
            },
            kind,
            args,
            cli: cli.clone(),
            path_entries: entries.to_vec(),
            open_url_on_detect: false,
            output_path,
        }
    }

    async fn wait_until_finished(manager: &ProcessManager, id: &str, kind: ProcessKind) -> ProcessSnapshot {
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let snap = manager.snapshot(id, kind);
            let done = !snap.status.is_busy() && snap.last_outcome.is_some();
            if done || Instant::now() > deadline {
                return snap;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// `HF_TEST_PROJECT=... cargo test -- --ignored --nocapture check_and_render_end_to_end`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn check_and_render_end_to_end() {
        let (manager, events, cli, entries, dir) = e2e_manager().await;

        // Check: exit code drives the outcome; a failed check is not an app error.
        manager
            .start(e2e_request("c", ProcessKind::Check, vec!["check".into()], &cli, &entries, &dir, None))
            .await
            .expect("start check");
        let check = wait_until_finished(&manager, "c", ProcessKind::Check).await;
        let outcome = check.last_outcome.clone().expect("check outcome");
        println!("check -> {:?} exit={:?} in {}ms", outcome.result, outcome.exit_code, outcome.duration_ms);
        assert_ne!(check.status, ProcessStatus::Error);

        // Render: runs to completion (success with FFmpeg, failure without).
        let options = crate::models::RenderOptions {
            quality: crate::models::RenderQuality::Draft,
            format: crate::models::RenderFormat::Mp4,
        };
        let output = default_render_output(&dir, "mp4").to_string_lossy().into_owned();
        manager
            .start(e2e_request(
                "r",
                ProcessKind::Render,
                render_args(&options, &output),
                &cli,
                &entries,
                &dir,
                Some(output.clone()),
            ))
            .await
            .expect("start render");
        let render = wait_until_finished(&manager, "r", ProcessKind::Render).await;
        let outcome = render.last_outcome.clone().expect("render outcome");
        println!(
            "render -> {:?} status={:?} output={:?} message={:?}",
            outcome.result, render.status, outcome.output_path, render.message
        );
        match outcome.result {
            RunResult::Success => {
                assert_eq!(outcome.output_path.as_deref(), Some(output.as_str()));
                assert!(std::path::Path::new(&output).is_file(), "output file missing");
                // The progress bar must have been fed by `@hf-progress` lines.
                let progress: Vec<(f32, Option<String>)> = events
                    .statuses
                    .lock()
                    .map(|all| {
                        all.iter()
                            .filter(|s| s.project_id == "r")
                            .filter_map(|s| s.progress.map(|p| (p, s.stage.clone())))
                            .collect()
                    })
                    .unwrap_or_default();
                println!("progress updates: {progress:?}");
                assert!(progress.iter().any(|(p, _)| *p > 0.0), "no progress reported");
            }
            RunResult::Failure => {
                assert_eq!(render.status, ProcessStatus::Error);
                assert!(render.message.is_some());
                assert!(outcome.output_path.is_none());
            }
            RunResult::Cancelled => panic!("render was not cancelled"),
        }

        // Cancel: stop shortly after start -> cancelled, whole tree gone.
        manager
            .start(e2e_request(
                "rc",
                ProcessKind::Render,
                render_args(&options, &output),
                &cli,
                &entries,
                &dir,
                Some(output.clone()),
            ))
            .await
            .expect("start render to cancel");
        // Cancel mid-render, once frame capture is under way (Chrome + FFmpeg alive),
        // or after 400 ms when the render cannot get that far.
        let wait_for_capture = matches!(outcome.result, RunResult::Success);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let snap = manager.snapshot("rc", ProcessKind::Render);
            // Frame capture: Chrome workers and FFmpeg are running by now.
            let far_enough = snap.progress.is_some_and(|p| p >= 40.0);
            if !wait_for_capture || far_enough || !snap.status.is_busy() || Instant::now() > deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if !wait_for_capture {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let at_cancel = manager.snapshot("rc", ProcessKind::Render);
        println!("cancelling at progress {:?} ({:?})", at_cancel.progress, at_cancel.stage);
        let pid = at_cancel.pid.expect("render pid");
        let tree = process_tree::snapshot_tree(pid);
        if wait_for_capture {
            assert!(tree.len() > 5, "expected Chrome/FFmpeg workers, tree: {tree:?}");
        }
        manager.stop("rc", ProcessKind::Render).await.expect("cancel");
        let cancelled = wait_until_finished(&manager, "rc", ProcessKind::Render).await;
        println!("cancel -> {:?} (tree of {})", cancelled.last_outcome.as_ref().map(|o| o.result), tree.len());
        assert_eq!(cancelled.status, ProcessStatus::Idle);
        assert_eq!(cancelled.last_outcome.map(|o| o.result), Some(RunResult::Cancelled));
        assert!(process_tree::alive(&tree).is_empty(), "leftovers after cancel");
        println!(
            "partial output left behind after cancel: {}",
            std::path::Path::new(&output).exists() && output != outcome.output_path.clone().unwrap_or_default()
        );

        tokio::time::sleep(LOG_FLUSH_INTERVAL * 3).await;
        let lines = events.lines.lock().map(|l| l.clone()).unwrap_or_default();
        assert!(!lines.iter().any(|l| l.text.starts_with("@hf-progress")), "progress JSON leaked into logs");
        for line in lines.iter().filter(|l| l.kind == ProcessKind::Render).take(12) {
            println!("  [render/{:?}] {}", line.stream, line.text);
        }
    }

    #[test]
    fn parses_render_progress() {
        assert_eq!(
            parse_render_progress(r#"@hf-progress {"code":"extract_video","pct":10}"#),
            Some(RenderProgress { pct: 10.0, stage: Some("Extract video".into()) })
        );
        assert_eq!(
            parse_render_progress(r#"@hf-progress {"code":"assemble","done":3,"total":10,"pct":92}"#)
                .and_then(|p| p.stage),
            Some("Assemble 3/10".into())
        );
        assert_eq!(
            parse_render_progress(r#"@hf-progress {"pct":7}"#).map(|p| p.pct),
            Some(7.0)
        );
        assert_eq!(parse_render_progress("Rendering 42%"), None);
        assert_eq!(parse_render_progress("@hf-progress not json"), None);
    }

    #[test]
    fn render_output_lives_in_renders_folder() {
        let path = default_render_output("/tmp/My Video", "mp4");
        let text = path.to_string_lossy();
        assert!(text.starts_with("/tmp/My Video/renders/My_Video_"), "{text}");
        assert!(text.ends_with(".mp4"));
    }

    #[test]
    fn preview_args_keep_process_attached() {
        let args = preview_args(4000);
        assert!(args.contains(&"--foreground".to_string()));
        assert!(args.contains(&"--no-open".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("4000"));
    }
}
