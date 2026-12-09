//! System check: `hyperframes doctor --json` and `hyperframes browser ensure`.
//!
//! `doctor --json` prints `{ ok, platform, arch, checks: [{ name, ok, detail,
//! hint?, optional? }], … }` and always exits 0; `ok` is false only when a
//! required check (Node.js, FFmpeg, FFprobe, Chrome, disk…) fails.

use crate::cli_job::{self, LineSink, OneShot};
use crate::models::{AppError, AppResult, CliLaunchKind, CliResolution, DoctorCheck, DoctorReport};
use serde::Deserialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const DOCTOR_TIMEOUT_DIRECT: Duration = Duration::from_secs(60);
/// npx may download the CLI first.
const DOCTOR_TIMEOUT_NPX: Duration = Duration::from_secs(300);
/// chrome-headless-shell is ~100 MB.
const BROWSER_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Deserialize)]
struct RawReport {
    ok: bool,
    #[serde(default)]
    platform: String,
    #[serde(default)]
    arch: String,
    #[serde(default)]
    checks: Vec<DoctorCheck>,
}

/// Runs `hyperframes doctor --json`.
pub async fn run(cli: &CliResolution, path_entries: &[PathBuf]) -> AppResult<DoctorReport> {
    let started = Instant::now();
    let args = ["doctor".to_string(), "--json".to_string()];
    let output = cli_job::run(
        OneShot {
            cli,
            args: &args,
            cwd: None,
            path_entries,
            timeout: match cli.kind {
                CliLaunchKind::Npx => DOCTOR_TIMEOUT_NPX,
                CliLaunchKind::Direct => DOCTOR_TIMEOUT_DIRECT,
            },
            label: "hyperframes doctor",
        },
        None,
    )
    .await?;
    let raw = parse(&output.stdout).map_err(|err| {
        if output.success {
            err
        } else {
            // Not JSON and a failure: the CLI itself could not run (old Node, …).
            output
                .into_result("hyperframes doctor")
                .err()
                .unwrap_or(err)
        }
    })?;
    Ok(DoctorReport {
        ok: raw.ok,
        platform: raw.platform,
        arch: raw.arch,
        checks: raw.checks,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// Runs `hyperframes browser ensure` (finds or downloads the Chrome used to
/// render). Returns the CLI's last line, normally the browser's path.
pub async fn ensure_browser(
    cli: &CliResolution,
    path_entries: &[PathBuf],
    on_line: Option<LineSink>,
) -> AppResult<String> {
    let args = ["browser".to_string(), "ensure".to_string()];
    let output = cli_job::run(
        OneShot {
            cli,
            args: &args,
            cwd: None,
            path_entries,
            timeout: BROWSER_TIMEOUT,
            label: "hyperframes browser ensure",
        },
        on_line,
    )
    .await?
    .into_result("hyperframes browser ensure")?;
    Ok(output
        .stdout
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("Chrome is ready")
        .to_string())
}

/// The JSON object in stdout (npx can print notices around it).
fn parse(stdout: &str) -> AppResult<RawReport> {
    let start = stdout.find('{');
    let end = stdout.rfind('}');
    let json = match (start, end) {
        (Some(start), Some(end)) if start < end => &stdout[start..=end],
        _ => {
            return Err(AppError::Process(
                "hyperframes doctor printed no report".to_string(),
            ));
        }
    };
    serde_json::from_str(json)
        .map_err(|err| AppError::Serialization(format!("unexpected hyperframes doctor output: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_doctor_output() {
        let stdout = r#"npm notice something
{
  "ok": false,
  "warnings": ["Docker"],
  "platform": "darwin",
  "arch": "arm64",
  "checks": [
    { "name": "Node.js", "ok": true, "detail": "v24.11.0 (darwin arm64)" },
    { "name": "FFmpeg", "ok": false, "detail": "Not found", "hint": "brew install ffmpeg" },
    { "name": "Docker", "ok": false, "detail": "Not found", "hint": "https://docs.docker.com/get-docker/", "optional": true }
  ],
  "_meta": { "version": "0.10.25" }
}"#;
        let report = parse(stdout).expect("parses");
        assert!(!report.ok);
        assert_eq!(report.platform, "darwin");
        assert_eq!(report.checks.len(), 3);
        assert_eq!(report.checks[1].hint.as_deref(), Some("brew install ffmpeg"));
        assert!(!report.checks[1].optional);
        assert!(report.checks[2].optional);
        assert!(parse("Error: something broke").is_err());
    }

    /// Real CLI: `cargo test -- --ignored --nocapture runs_real_doctor`
    #[tokio::test]
    #[ignore]
    async fn runs_real_doctor() {
        let resolver = crate::env_resolver::EnvResolver::default();
        let settings = crate::models::AppSettings::default();
        let entries = resolver.effective_path(&settings).await;
        let cli = crate::env_resolver::resolve_cli(&entries, &settings).expect("CLI");
        let report = run(&cli, &entries).await.expect("doctor");
        println!("ok={} in {}ms", report.ok, report.duration_ms);
        for check in &report.checks {
            println!("  {} {} — {}", if check.ok { "✓" } else { "✗" }, check.name, check.detail);
        }
        assert!(report.checks.iter().any(|c| c.name == "Node.js"));
    }
}
