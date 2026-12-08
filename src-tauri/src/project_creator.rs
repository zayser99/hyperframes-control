//! Creates new HyperFrames projects with `hyperframes init`.
//!
//! `init <name>` scaffolds `<cwd>/<name>` (index.html, hyperframes.json, meta.json,
//! package.json, AGENTS.md, CLAUDE.md; examples add compositions/ and assets/). The
//! request is validated up front so the CLI never sees a dangerous argument, the
//! run is time-limited and killed as a whole tree, and a folder the run created is
//! removed again when it fails (a failed `--example` download leaves one behind).

use crate::env_resolver::cli_command;
use crate::models::{AppError, AppResult, CliLaunchKind, CliResolution, CreateProjectRequest};
use crate::process_tree::{self, KillTarget};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// `--resolution` presets accepted by `hyperframes init` (see `init --help`).
pub const RESOLUTIONS: &[&str] = &[
    "landscape",
    "portrait",
    "square",
    "landscape-4k",
    "portrait-4k",
    "square-4k",
    "landscape-1440p",
    "portrait-1440p",
    "square-1440p",
];

const MAX_NAME_LEN: usize = 100;
/// Examples are downloaded from the HyperFrames registry; npx may also have to
/// download the CLI itself on first use.
const TIMEOUT_DIRECT: Duration = Duration::from_secs(120);
const TIMEOUT_NPX: Duration = Duration::from_secs(300);
const KILL_GRACE: Duration = Duration::from_secs(3);

/// A validated request, ready to run.
#[derive(Debug)]
pub struct PreparedInit {
    /// Folder `init` runs in (canonical).
    pub parent: PathBuf,
    /// The project folder `init` will create.
    pub target: PathBuf,
    /// Arguments after the CLI program / npx prefix.
    pub args: Vec<String>,
    /// The target did not exist before: safe to remove if the run fails.
    target_is_new: bool,
}

/// Validates the request and builds the `init` arguments. Touches the file
/// system only to inspect the parent and target folders.
pub fn prepare(request: &CreateProjectRequest) -> AppResult<PreparedInit> {
    let name = validate_name(&request.name)?;

    let parent_raw = request.parent_dir.trim();
    if parent_raw.is_empty() {
        return Err(AppError::InvalidInput("choose a folder to create the project in".into()));
    }
    let parent_path = Path::new(parent_raw);
    if !parent_path.is_absolute() {
        return Err(AppError::InvalidPath(format!("{parent_raw} is not an absolute path")));
    }
    if !parent_path.is_dir() {
        return Err(AppError::InvalidPath(format!("{parent_raw} is not an existing folder")));
    }
    let parent = std::fs::canonicalize(parent_path)
        .map_err(|err| AppError::InvalidPath(format!("{parent_raw}: {err}")))?;
    let parent = strip_verbatim(parent);

    let target = parent.join(&name);
    let target_is_new = match std::fs::symlink_metadata(&target) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Err(err) => return Err(AppError::Io(format!("{}: {err}", target.display()))),
        Ok(meta) if !meta.is_dir() => {
            return Err(AppError::InvalidInput(format!(
                "a file named \"{name}\" already exists in that folder"
            )));
        }
        Ok(_) => {
            let empty = std::fs::read_dir(&target)
                .map_err(|err| AppError::Io(format!("{}: {err}", target.display())))?
                .next()
                .is_none();
            if !empty {
                return Err(AppError::InvalidInput(format!(
                    "the folder \"{name}\" already exists and is not empty"
                )));
            }
            false
        }
    };

    let resolution = request.resolution.trim();
    if !RESOLUTIONS.contains(&resolution) {
        return Err(AppError::InvalidInput(format!("unknown resolution \"{resolution}\"")));
    }

    let mut args = vec![
        "init".to_string(),
        name,
        "--non-interactive".to_string(),
        "--resolution".to_string(),
        resolution.to_string(),
    ];
    if let Some(example) = request.example.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
        if !is_valid_example(example) {
            return Err(AppError::InvalidInput(format!("invalid example name \"{example}\"")));
        }
        if example != "blank" {
            args.push("--example".to_string());
            args.push(example.to_string());
        }
    }
    if request.tailwind {
        args.push("--tailwind".to_string());
    }
    if !request.install_skills {
        args.push("--skip-skills".to_string());
    }

    Ok(PreparedInit {
        parent,
        target,
        args,
        target_is_new,
    })
}

/// Runs `hyperframes init`. On failure the error carries the CLI's own reason and
/// a folder created by this run is removed.
pub async fn run(prepared: &PreparedInit, cli: &CliResolution, path_entries: &[PathBuf]) -> AppResult<()> {
    let result = run_cli(prepared, cli, path_entries).await;
    if result.is_err() && prepared.target_is_new && prepared.target.exists() {
        if let Err(err) = std::fs::remove_dir_all(&prepared.target) {
            eprintln!("[init] could not remove {}: {err}", prepared.target.display());
        }
    }
    result?;
    if !prepared.target.join("index.html").is_file() {
        return Err(AppError::Process(format!(
            "hyperframes init finished but {} has no index.html",
            prepared.target.display()
        )));
    }
    Ok(())
}

async fn run_cli(prepared: &PreparedInit, cli: &CliResolution, path_entries: &[PathBuf]) -> AppResult<()> {
    let mut cmd = cli_command(cli, &prepared.args, path_entries)?;
    cmd.current_dir(&prepared.parent)
        .env("NO_COLOR", "1")
        .env("FORCE_COLOR", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0); // own group: a timeout kills npx, node and anything they started

    let child = cmd
        .spawn()
        .map_err(|err| AppError::Process(format!("failed to start {}: {err}", cli.program)))?;
    let pid = child
        .id()
        .ok_or_else(|| AppError::Process("hyperframes init exited immediately".into()))?;

    #[cfg(windows)]
    let job = match (process_tree::JobObject::new_kill_on_close(), child.raw_handle()) {
        (Ok(job), Some(handle)) => job.assign(handle as _).ok().map(|()| std::sync::Arc::new(job)),
        _ => None,
    };
    let target = KillTarget {
        root_pid: pid,
        process_group: if cfg!(unix) { Some(pid) } else { None },
        #[cfg(windows)]
        job,
    };

    let timeout = match cli.kind {
        CliLaunchKind::Npx => TIMEOUT_NPX,
        CliLaunchKind::Direct => TIMEOUT_DIRECT,
    };
    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(result) => result.map_err(|err| AppError::Process(format!("hyperframes init: {err}")))?,
        Err(_) => {
            process_tree::terminate_tree(target, KILL_GRACE, None).await;
            return Err(AppError::Process(format!(
                "hyperframes init did not finish within {}s",
                timeout.as_secs()
            )));
        }
    };
    if output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let code = output
        .status
        .code()
        .map_or_else(|| "a signal".to_string(), |c| format!("code {c}"));
    Err(AppError::Process(format!(
        "hyperframes init failed (exit {code}): {}",
        failure_reason(&stderr, &stdout)
    )))
}

/// Folder-name rules that hold on macOS and Windows alike.
fn validate_name(raw: &str) -> AppResult<String> {
    let name = raw.trim();
    let invalid = |why: &str| Err(AppError::InvalidInput(format!("invalid project name: {why}")));
    if name.is_empty() {
        return invalid("it cannot be empty");
    }
    if name.chars().count() > MAX_NAME_LEN {
        return invalid("it is too long");
    }
    if name.starts_with('.') || name.starts_with('-') {
        return invalid("it cannot start with \".\" or \"-\"");
    }
    if name.ends_with('.') {
        return invalid("it cannot end with \".\"");
    }
    if let Some(c) = name
        .chars()
        .find(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return invalid(&format!("it cannot contain \"{}\"", c.escape_default()));
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        return invalid("that name is reserved on Windows");
    }
    Ok(name.to_string())
}

/// Registry item names: lowercase slugs (also keeps flags out of `--example`).
fn is_valid_example(name: &str) -> bool {
    name.len() <= 64
        && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The CLI's own explanation: the last lines of stderr, else of stdout.
fn failure_reason(stderr: &str, stdout: &str) -> String {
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

/// Windows `canonicalize` returns `\\?\C:\…`; the CLI and the UI want `C:\…`.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(stripped) = text.strip_prefix(r"\\?\") {
            if !stripped.starts_with("UNC\\") {
                return PathBuf::from(stripped);
            }
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(parent: &Path, name: &str) -> CreateProjectRequest {
        CreateProjectRequest {
            parent_dir: parent.to_string_lossy().into_owned(),
            name: name.to_string(),
            resolution: "landscape".to_string(),
            example: None,
            tailwind: false,
            install_skills: false,
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hfc-init-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn validates_names() {
        for ok in ["my-video", "Mi Video 2", "intro_v1.2", "árbol"] {
            assert!(validate_name(ok).is_ok(), "{ok} should be valid");
        }
        for bad in ["", "   ", ".hidden", "-rf", "a/b", "a\\b", "what?", "x:y", "dot.", "CON", "com1.txt", "a\u{0007}b"] {
            assert!(validate_name(bad).is_err(), "{bad:?} should be rejected");
        }
        assert_eq!(validate_name("  padded  ").ok().as_deref(), Some("padded"));
        assert!(validate_name(&"x".repeat(MAX_NAME_LEN + 1)).is_err());
    }

    #[test]
    fn validates_examples() {
        assert!(is_valid_example("warm-grain"));
        assert!(is_valid_example("blank"));
        assert!(!is_valid_example("--tailwind"));
        assert!(!is_valid_example("Warm Grain"));
        assert!(!is_valid_example("../x"));
    }

    #[test]
    fn builds_arguments() {
        let parent = temp_dir("args");
        let mut req = request(&parent, "promo");
        req.resolution = "portrait".into();
        req.example = Some("warm-grain".into());
        req.tailwind = true;
        let prepared = prepare(&req).expect("valid");
        assert_eq!(
            prepared.args,
            [
                "init", "promo", "--non-interactive", "--resolution", "portrait", "--example", "warm-grain",
                "--tailwind", "--skip-skills"
            ]
        );
        assert!(prepared.target_is_new);

        req.example = Some("blank".into());
        req.tailwind = false;
        req.install_skills = true;
        let prepared = prepare(&req).expect("valid");
        assert_eq!(prepared.args, ["init", "promo", "--non-interactive", "--resolution", "portrait"]);
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn rejects_bad_targets() {
        let parent = temp_dir("targets");
        assert!(prepare(&request(Path::new("relative/dir"), "x")).is_err());
        assert!(prepare(&request(&parent.join("missing"), "x")).is_err());

        let mut bad_res = request(&parent, "x");
        bad_res.resolution = "8k".into();
        assert!(prepare(&bad_res).is_err());

        std::fs::create_dir_all(parent.join("full")).expect("mkdir");
        std::fs::write(parent.join("full/index.html"), "x").expect("write");
        assert!(prepare(&request(&parent, "full")).is_err(), "non-empty folder");

        std::fs::write(parent.join("file"), "x").expect("write");
        assert!(prepare(&request(&parent, "file")).is_err(), "existing file");

        std::fs::create_dir_all(parent.join("empty")).expect("mkdir");
        let prepared = prepare(&request(&parent, "empty")).expect("empty folder is fine");
        assert!(!prepared.target_is_new, "an existing folder is never removed");
        let _ = std::fs::remove_dir_all(parent);
    }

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

    /// Real CLI: `HF_TEST_INIT=1 cargo test -- --ignored --nocapture creates_real_projects`
    #[tokio::test]
    #[ignore]
    async fn creates_real_projects() {
        let resolver = crate::env_resolver::EnvResolver::default();
        let settings = crate::models::AppSettings::default();
        let entries = resolver.effective_path(&settings).await;
        let cli = crate::env_resolver::resolve_cli(&entries, &settings).expect("CLI");
        let parent = temp_dir("real");

        let mut req = request(&parent, "Mi Video");
        req.resolution = "portrait".into();
        let prepared = prepare(&req).expect("valid");
        run(&prepared, &cli, &entries).await.expect("init");
        let html = std::fs::read_to_string(prepared.target.join("index.html")).expect("index.html");
        assert!(html.contains("data-width=\"1080\""), "portrait canvas");
        println!("created {}", prepared.target.display());

        // A failing example download must not leave a folder behind.
        let mut bad = request(&parent, "broken");
        bad.example = Some("does-not-exist".into());
        let prepared = prepare(&bad).expect("valid");
        let err = run(&prepared, &cli, &entries).await.expect_err("unknown example");
        println!("expected failure: {err}");
        assert!(err.to_string().contains("not found"), "{err}");
        assert!(!prepared.target.exists(), "failed run removed its folder");

        let _ = std::fs::remove_dir_all(parent);
    }
}
