//! One-shot CLI runs (`init`, `doctor`, `browser ensure`).
//!
//! Unlike the long-lived preview / check / render processes owned by the
//! `ProcessManager`, these runs are awaited by a single IPC command: they are
//! time-limited, killed as a whole process tree on timeout, and their output is
//! captured in full and optionally streamed line by line (for progress text).

use crate::env_resolver::cli_command;
use crate::models::{AppError, AppResult, CliResolution};
use crate::process_tree::{self, KillTarget};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

const KILL_GRACE: Duration = Duration::from_secs(3);
/// Grandchildren can keep the pipes open after the CLI exits; stop reading then.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// Receives each output line (stdout and stderr, ANSI codes removed).
pub type LineSink = Arc<dyn Fn(&str) + Send + Sync>;

/// What to run.
pub struct OneShot<'a> {
    pub cli: &'a CliResolution,
    /// Arguments after the CLI program / npx prefix.
    pub args: &'a [String],
    pub cwd: Option<&'a Path>,
    pub path_entries: &'a [PathBuf],
    pub timeout: Duration,
    /// Used in error messages, e.g. "hyperframes init".
    pub label: &'a str,
}

/// A finished run (successful or not).
#[derive(Debug)]
pub struct OneShotOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl OneShotOutput {
    /// `Ok(self)` on success, else an error carrying the CLI's own reason.
    pub fn into_result(self, label: &str) -> AppResult<Self> {
        if self.success {
            return Ok(self);
        }
        let code = self
            .code
            .map_or_else(|| "a signal".to_string(), |c| format!("code {c}"));
        Err(AppError::Process(format!(
            "{label} failed (exit {code}): {}",
            failure_reason(&self.stderr, &self.stdout)
        )))
    }
}

/// Runs the CLI to completion. Errors only when it cannot start or times out;
/// a non-zero exit is reported in the output (see [`OneShotOutput::into_result`]).
pub async fn run(job: OneShot<'_>, on_line: Option<LineSink>) -> AppResult<OneShotOutput> {
    let mut cmd = cli_command(job.cli, job.args, job.path_entries)?;
    if let Some(cwd) = job.cwd {
        cmd.current_dir(cwd);
    }
    cmd.env("NO_COLOR", "1")
        .env("FORCE_COLOR", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0); // own group: a timeout kills npx, node and anything they started

    let mut child = cmd
        .spawn()
        .map_err(|err| AppError::Process(format!("failed to start {}: {err}", job.cli.program)))?;
    let pid = child
        .id()
        .ok_or_else(|| AppError::Process(format!("{} exited immediately", job.label)))?;

    #[cfg(windows)]
    let job_object = match (process_tree::JobObject::new_kill_on_close(), child.raw_handle()) {
        (Ok(object), Some(handle)) => object.assign(handle as _).ok().map(|()| Arc::new(object)),
        _ => None,
    };
    let target = KillTarget {
        root_pid: pid,
        process_group: if cfg!(unix) { Some(pid) } else { None },
        #[cfg(windows)]
        job: job_object,
    };

    let mut out_task = tokio::spawn(collect(child.stdout.take(), on_line.clone()));
    let mut err_task = tokio::spawn(collect(child.stderr.take(), on_line));

    let status = match tokio::time::timeout(job.timeout, child.wait()).await {
        Ok(result) => result.map_err(|err| AppError::Process(format!("{}: {err}", job.label)))?,
        Err(_) => {
            process_tree::terminate_tree(target, KILL_GRACE, None).await;
            out_task.abort();
            err_task.abort();
            return Err(AppError::Process(format!(
                "{} did not finish within {}",
                job.label,
                format_duration(job.timeout)
            )));
        }
    };

    let stdout = drain(&mut out_task).await;
    let stderr = drain(&mut err_task).await;
    // `target` drops here; on Windows closing the job reaps anything left behind.
    Ok(OneShotOutput {
        success: status.success(),
        code: status.code(),
        stdout,
        stderr,
    })
}

async fn drain(task: &mut tokio::task::JoinHandle<String>) -> String {
    match tokio::time::timeout(DRAIN_GRACE, &mut *task).await {
        Ok(Ok(text)) => text,
        Ok(Err(_)) => String::new(),
        Err(_) => {
            task.abort();
            String::new()
        }
    }
}

/// Reads a pipe to the end. Lines are split on `\n` and `\r` (spinners and
/// progress bars redraw with `\r`) and forwarded to the sink as they arrive.
async fn collect<R: AsyncRead + Unpin>(reader: Option<R>, sink: Option<LineSink>) -> String {
    let Some(mut reader) = reader else {
        return String::new();
    };
    let mut all = Vec::new();
    let mut pending = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let read = match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        all.extend_from_slice(&buf[..read]);
        if let Some(sink) = &sink {
            for &byte in &buf[..read] {
                if byte == b'\n' || byte == b'\r' {
                    emit_line(sink, &pending);
                    pending.clear();
                } else {
                    pending.push(byte);
                }
            }
        }
    }
    if let Some(sink) = &sink {
        emit_line(sink, &pending);
    }
    strip_ansi(&String::from_utf8_lossy(&all))
}

fn emit_line(sink: &LineSink, bytes: &[u8]) {
    let line = strip_ansi(&String::from_utf8_lossy(bytes));
    let line = line.trim();
    if !line.is_empty() {
        sink(line);
    }
}

fn strip_ansi(text: &str) -> String {
    static ANSI: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07]*\x07").ok());
    match ANSI.as_ref() {
        Some(re) => re.replace_all(text, "").into_owned(),
        None => text.to_string(),
    }
}

/// The CLI's own explanation: the last lines of stderr, else of stdout.
pub fn failure_reason(stderr: &str, stdout: &str) -> String {
    let source = if stderr.trim().is_empty() { stdout } else { stderr };
    let lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return "no output".to_string();
    }
    lines[lines.len().saturating_sub(3)..].join(" ")
}

fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs >= 120 && secs.is_multiple_of(60) {
        format!("{} minutes", secs / 60)
    } else {
        format!("{secs}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn extracts_failure_reason() {
        let stderr = "\nFailed to scaffold example \"nope\": Item \"nope\" not found in registry.\nUse --example blank for offline use.\n";
        assert_eq!(
            failure_reason(stderr, "ignored"),
            "Failed to scaffold example \"nope\": Item \"nope\" not found in registry. Use --example blank for offline use."
        );
        assert_eq!(failure_reason("  ", "a\nb\nc\nd"), "b c d");
        assert_eq!(failure_reason("", ""), "no output");
    }

    #[test]
    fn strips_ansi_codes() {
        assert_eq!(strip_ansi("\x1b[32m✓\x1b[0m done\x1b[2K"), "✓ done");
    }

    #[tokio::test]
    async fn streams_lines_split_on_cr_and_lf() {
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink_lines = lines.clone();
        let sink: LineSink = Arc::new(move |line| {
            if let Ok(mut lines) = sink_lines.lock() {
                lines.push(line.to_string());
            }
        });
        let input: &[u8] = b"Video: 640x360\nDownloading 10%\rDownloading 90%\r\n\x1b[1mCreated v/\x1b[0m";
        let all = collect(Some(input), Some(sink)).await;
        assert_eq!(all, "Video: 640x360\nDownloading 10%\rDownloading 90%\r\nCreated v/");
        let lines = lines.lock().map(|l| l.clone()).unwrap_or_default();
        assert_eq!(lines, ["Video: 640x360", "Downloading 10%", "Downloading 90%", "Created v/"]);
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(Duration::from_secs(90)), "90s");
        assert_eq!(format_duration(Duration::from_secs(1800)), "30 minutes");
    }
}
