//! PATH and `hyperframes` binary discovery.
//!
//! GUI apps launched outside a terminal (especially macOS `.app` bundles started
//! from Finder/Dock) inherit a minimal PATH such as `/usr/bin:/bin:/usr/sbin:/sbin`,
//! which misses Node version managers (nvm, fnm, volta), Homebrew, pnpm and npm
//! global bins. This module rebuilds the user's real PATH:
//!
//! * macOS / Linux: ask the user's login shell (`$SHELL -l -i -c 'printf $PATH'`).
//! * Windows: read the user + system `Path` values from the registry.
//!
//! In both cases the inherited PATH and a list of well-known tool directories are
//! appended as a safety net.

use crate::models::{
    AppError, AppResult, AppSettings, CliLaunchKind, CliResolution, CliSource, CliTestResult,
    EnvironmentInfo, PathSource,
};
use regex::Regex;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::RwLock;

/// `CREATE_NO_WINDOW` process creation flag: prevents console windows from flashing.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Arguments used to run the CLI through npx when no global binary exists.
const NPX_PACKAGE_ARGS: [&str; 2] = ["--yes", "hyperframes@latest"];

/// Minimum Node.js version required by the HyperFrames CLI.
const MIN_NODE_VERSION: (u64, u64) = (22, 19);

#[cfg(unix)]
const SHELL_PATH_BEGIN: &str = "__HF_PATH_BEGIN__";
#[cfg(unix)]
const SHELL_PATH_END: &str = "__HF_PATH_END__";

static SEMVER_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"v?(\d+)\.(\d+)\.(\d+)([0-9A-Za-z.+\-]*)").ok());

// ---------------------------------------------------------------------------
// Resolved PATH cache
// ---------------------------------------------------------------------------

/// The user's PATH as discovered at startup.
#[derive(Debug, Clone)]
pub struct ResolvedPath {
    pub entries: Vec<PathBuf>,
    pub source: PathSource,
}

/// Tauri-managed state that caches the (relatively slow) PATH discovery.
#[derive(Default)]
pub struct EnvResolver {
    cache: RwLock<Option<ResolvedPath>>,
}

impl EnvResolver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the cached user PATH, resolving it on first use.
    pub async fn user_path(&self) -> ResolvedPath {
        if let Some(cached) = self.cache.read().await.as_ref() {
            return cached.clone();
        }
        self.refresh().await
    }

    /// Re-queries the user's shell / registry and replaces the cache.
    pub async fn refresh(&self) -> ResolvedPath {
        let resolved = resolve_user_path().await;
        *self.cache.write().await = Some(resolved.clone());
        resolved
    }

    /// PATH entries to use for spawned processes, honoring the Node bin override.
    pub async fn effective_path(&self, settings: &AppSettings) -> Vec<PathBuf> {
        let base = self.user_path().await;
        effective_path(&base, settings)
    }
}

/// Prepends the optional Node bin directory override to the user PATH.
pub fn effective_path(base: &ResolvedPath, settings: &AppSettings) -> Vec<PathBuf> {
    let mut entries = Vec::with_capacity(base.entries.len() + 1);
    if let Some(dir) = non_empty(settings.node_bin_dir_override.as_deref()) {
        let dir = PathBuf::from(dir);
        if dir.is_dir() {
            entries.push(dir);
        }
    }
    entries.extend(base.entries.iter().cloned());
    dedupe(entries)
}

async fn resolve_user_path() -> ResolvedPath {
    let (primary, source) = match query_os_path().await {
        Some(entries) if !entries.is_empty() => (entries, os_path_source()),
        _ => (Vec::new(), PathSource::Inherited),
    };

    let mut entries = primary;
    if let Some(inherited) = std::env::var_os("PATH") {
        entries.extend(std::env::split_paths(&inherited));
    }
    entries.extend(well_known_dirs());

    let entries = entries
        .into_iter()
        .filter(|entry| !entry.as_os_str().is_empty())
        .map(expand_home)
        .collect();
    ResolvedPath {
        entries: dedupe(entries),
        source,
    }
}

/// Expands a leading `~` (some shell configs export it literally into PATH).
fn expand_home(entry: PathBuf) -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    match (entry.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => entry,
    }
}

#[cfg(unix)]
fn os_path_source() -> PathSource {
    PathSource::LoginShell
}

#[cfg(windows)]
fn os_path_source() -> PathSource {
    PathSource::Registry
}

// ---------------------------------------------------------------------------
// Unix: login shell query
// ---------------------------------------------------------------------------

#[cfg(unix)]
async fn query_os_path() -> Option<Vec<PathBuf>> {
    let shell = login_shell();
    // Interactive + login first: nvm/fnm are usually initialized in ~/.zshrc / ~/.bashrc.
    if let Some(entries) = query_shell_path(&shell, &["-l", "-i", "-c"]).await {
        return Some(entries);
    }
    query_shell_path(&shell, &["-l", "-c"]).await
}

#[cfg(unix)]
async fn query_shell_path(shell: &str, flags: &[&str]) -> Option<Vec<PathBuf>> {
    let is_fish = Path::new(shell)
        .file_name()
        .is_some_and(|name| name == "fish");
    let script = if is_fish {
        format!("printf '{SHELL_PATH_BEGIN}%s{SHELL_PATH_END}' (string join : $PATH)")
    } else {
        format!("printf '{SHELL_PATH_BEGIN}%s{SHELL_PATH_END}' \"$PATH\"")
    };

    let mut cmd = Command::new(shell);
    cmd.args(flags)
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("TERM", "dumb")
        .kill_on_drop(true);

    let output = tokio::time::timeout(Duration::from_secs(8), cmd.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let start = text.rfind(SHELL_PATH_BEGIN)? + SHELL_PATH_BEGIN.len();
    let end = start + text[start..].find(SHELL_PATH_END)?;
    let raw = &text[start..end];
    let entries: Vec<PathBuf> = std::env::split_paths(raw).collect();
    (!entries.is_empty()).then_some(entries)
}

/// The user's login shell: `$SHELL`, then the passwd database, then a platform default.
#[cfg(unix)]
fn login_shell() -> String {
    if let Some(shell) = std::env::var("SHELL").ok().filter(|s| !s.trim().is_empty()) {
        return shell;
    }
    if let Some(shell) = passwd_shell() {
        return shell;
    }
    if cfg!(target_os = "macos") {
        "/bin/zsh".to_string()
    } else {
        "/bin/sh".to_string()
    }
}

#[cfg(unix)]
fn passwd_shell() -> Option<String> {
    // SAFETY: getpwuid returns a pointer into static storage (or null); we copy the
    // string out immediately and never hold the pointer across other libc calls.
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_shell.is_null() {
            return None;
        }
        let shell = std::ffi::CStr::from_ptr((*pw).pw_shell)
            .to_string_lossy()
            .into_owned();
        (!shell.is_empty()).then_some(shell)
    }
}

#[cfg(unix)]
fn well_known_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);

    if let Some(pnpm_home) = std::env::var_os("PNPM_HOME") {
        dirs.push(PathBuf::from(pnpm_home));
    }
    if let Some(home) = &home {
        if let Some(nvm_bin) = nvm_default_bin(home) {
            dirs.push(nvm_bin);
        }
        for rel in [
            ".volta/bin",
            "Library/pnpm",
            ".local/share/pnpm",
            ".local/share/fnm/aliases/default/bin",
            "Library/Application Support/fnm/aliases/default/bin",
            ".bun/bin",
            ".npm-global/bin",
            ".local/bin",
            ".asdf/shims",
            ".local/share/mise/shims",
        ] {
            dirs.push(home.join(rel));
        }
    }
    for abs in [
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ] {
        dirs.push(PathBuf::from(abs));
    }
    dirs.into_iter().filter(|dir| dir.is_dir()).collect()
}

/// Best-effort guess of nvm's default Node bin dir, used only as a fallback when
/// the login shell query fails.
#[cfg(unix)]
fn nvm_default_bin(home: &Path) -> Option<PathBuf> {
    let nvm_dir = std::env::var_os("NVM_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".nvm"));
    let versions_dir = nvm_dir.join("versions/node");
    let alias = std::fs::read_to_string(nvm_dir.join("alias/default"))
        .ok()
        .map(|s| s.trim().trim_start_matches('v').to_string())
        .unwrap_or_default();

    let mut versions: Vec<((u64, u64, u64), PathBuf)> = std::fs::read_dir(&versions_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = parse_semver(&name)?;
            let numeric = name.trim_start_matches('v');
            // Keep versions matching the alias prefix ("24", "24.11"), or all when the
            // alias is symbolic ("node", "lts/*") or missing.
            let alias_is_numeric = alias.chars().next().is_some_and(|c| c.is_ascii_digit());
            let matches = !alias_is_numeric
                || numeric == alias
                || numeric.starts_with(&format!("{alias}."));
            matches.then(|| (version, entry.path().join("bin")))
        })
        .collect();
    versions.sort_by(|a, b| a.0.cmp(&b.0));
    versions.pop().map(|(_, bin)| bin)
}

// ---------------------------------------------------------------------------
// Windows: registry query
// ---------------------------------------------------------------------------

#[cfg(windows)]
async fn query_os_path() -> Option<Vec<PathBuf>> {
    tokio::task::spawn_blocking(read_registry_path)
        .await
        .ok()
        .flatten()
}

#[cfg(windows)]
fn read_registry_path() -> Option<Vec<PathBuf>> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let read = |root: RegKey, subkey: &str| -> Option<String> {
        root.open_subkey(subkey)
            .ok()?
            .get_value::<String, _>("Path")
            .ok()
    };
    let system = read(
        RegKey::predef(HKEY_LOCAL_MACHINE),
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    );
    let user = read(RegKey::predef(HKEY_CURRENT_USER), "Environment");
    if system.is_none() && user.is_none() {
        return None;
    }

    // Windows composes the process PATH as system entries followed by user entries.
    let mut entries = Vec::new();
    for raw in [system, user].into_iter().flatten() {
        let expanded = expand_windows_env_vars(&raw);
        entries.extend(
            expanded
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
        );
    }
    Some(entries)
}

/// Expands `%VAR%` references using the current process environment.
#[cfg(windows)]
fn expand_windows_env_vars(input: &str) -> String {
    static VAR_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"%([^%]+)%").ok());
    match VAR_RE.as_ref() {
        Some(re) => re
            .replace_all(input, |caps: &regex::Captures| {
                std::env::var(&caps[1]).unwrap_or_else(|_| caps[0].to_string())
            })
            .into_owned(),
        None => input.to_string(),
    }
}

#[cfg(windows)]
fn well_known_dirs() -> Vec<PathBuf> {
    let env_dir = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = Vec::new();

    if let Some(dir) = env_dir("PNPM_HOME") {
        dirs.push(dir);
    }
    if let Some(dir) = env_dir("NVM_SYMLINK") {
        dirs.push(dir);
    }
    if let Some(appdata) = env_dir("APPDATA") {
        dirs.push(appdata.join("npm"));
        dirs.push(appdata.join(r"fnm\aliases\default"));
    }
    if let Some(local) = env_dir("LOCALAPPDATA") {
        dirs.push(local.join("pnpm"));
        dirs.push(local.join(r"Volta\bin"));
    }
    if let Some(profile) = env_dir("USERPROFILE") {
        dirs.push(profile.join(r".volta\bin"));
        dirs.push(profile.join(r".bun\bin"));
        dirs.push(profile.join(r"scoop\shims"));
    }
    if let Some(program_files) = env_dir("ProgramFiles") {
        dirs.push(program_files.join("nodejs"));
        dirs.push(program_files.join(r"Volta"));
    }
    dirs.into_iter().filter(|dir| dir.is_dir()).collect()
}

// ---------------------------------------------------------------------------
// Executable lookup
// ---------------------------------------------------------------------------

/// Finds `name` in the given PATH entries.
///
/// On Windows the `PATHEXT` extensions are tried (npm installs `hyperframes.cmd`);
/// extensionless shell shims are ignored there because they cannot be spawned.
pub fn find_executable(name: &str, entries: &[PathBuf]) -> Option<PathBuf> {
    let candidates = executable_names(name);
    entries.iter().find_map(|dir| {
        candidates
            .iter()
            .map(|candidate| dir.join(candidate))
            .find(|path| is_executable(path))
    })
}

#[cfg(unix)]
fn executable_names(name: &str) -> Vec<String> {
    vec![name.to_string()]
}

#[cfg(windows)]
fn executable_names(name: &str) -> Vec<String> {
    if Path::new(name).extension().is_some() {
        return vec![name.to_string()];
    }
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    pathext
        .split(';')
        .map(str::trim)
        .filter(|ext| !ext.is_empty())
        .map(|ext| format!("{name}{}", ext.to_ascii_lowercase()))
        .collect()
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(windows)]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

// ---------------------------------------------------------------------------
// CLI resolution & command building
// ---------------------------------------------------------------------------

/// Picks how to launch HyperFrames: settings override, then PATH, then npx fallback.
pub fn resolve_cli(entries: &[PathBuf], settings: &AppSettings) -> AppResult<CliResolution> {
    if let Some(raw) = non_empty(settings.cli_path_override.as_deref()) {
        let path = PathBuf::from(raw);
        if !path.is_absolute() {
            return Err(AppError::InvalidPath(format!(
                "the CLI override must be an absolute path: {raw}"
            )));
        }
        if !path.is_file() {
            return Err(AppError::CliNotFound(format!(
                "the CLI override does not exist or is not a file: {raw}"
            )));
        }
        return Ok(CliResolution {
            kind: CliLaunchKind::Direct,
            source: CliSource::Override,
            program: path.to_string_lossy().into_owned(),
            prefix_args: Vec::new(),
        });
    }

    if let Some(path) = find_executable("hyperframes", entries) {
        return Ok(CliResolution {
            kind: CliLaunchKind::Direct,
            source: CliSource::Path,
            program: path.to_string_lossy().into_owned(),
            prefix_args: Vec::new(),
        });
    }

    if settings.allow_npx_fallback {
        if let Some(npx) = find_executable("npx", entries) {
            return Ok(CliResolution {
                kind: CliLaunchKind::Npx,
                source: CliSource::NpxFallback,
                program: npx.to_string_lossy().into_owned(),
                prefix_args: NPX_PACKAGE_ARGS.iter().map(|s| s.to_string()).collect(),
            });
        }
    }

    Err(AppError::CliNotFound(
        "`hyperframes` was not found on PATH. Install it globally (`pnpm add -g hyperframes` \
         or `npm i -g hyperframes`), enable the npx fallback, or set the binary path in Settings."
            .to_string(),
    ))
}

/// Builds a PATH value for a spawned CLI: the CLI's own directory first (so
/// `#!/usr/bin/env node` shims find the Node next to them), then `entries`.
pub fn spawn_path_value(cli: &CliResolution, entries: &[PathBuf]) -> AppResult<OsString> {
    let mut all = Vec::with_capacity(entries.len() + 1);
    if let Some(parent) = Path::new(&cli.program).parent() {
        all.push(parent.to_path_buf());
    }
    all.extend(entries.iter().cloned());
    std::env::join_paths(dedupe(all)).map_err(|err| AppError::InvalidPath(err.to_string()))
}

/// Creates a `tokio` command for `hyperframes <args...>` with the resolved PATH.
/// Callers configure stdio, working directory and process grouping.
pub fn cli_command(cli: &CliResolution, args: &[String], entries: &[PathBuf]) -> AppResult<Command> {
    let path_value = spawn_path_value(cli, entries)?;
    let mut cmd = Command::new(&cli.program);
    cmd.args(&cli.prefix_args).args(args).env("PATH", path_value);
    hide_console_window(&mut cmd);
    Ok(cmd)
}

/// Prevents a console window from flashing on Windows; no-op elsewhere.
pub fn hide_console_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

// ---------------------------------------------------------------------------
// Settings view helpers
// ---------------------------------------------------------------------------

pub async fn environment_info(resolver: &EnvResolver, settings: &AppSettings) -> EnvironmentInfo {
    let base = resolver.user_path().await;
    let entries = effective_path(&base, settings);
    let (cli, cli_error) = match resolve_cli(&entries, settings) {
        Ok(cli) => (Some(cli), None),
        Err(err) => (None, Some(err.to_string())),
    };
    EnvironmentInfo {
        platform: std::env::consts::OS.to_string(),
        path_source: base.source,
        path_entries: entries
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        node_path: find_executable("node", &entries).map(|p| p.to_string_lossy().into_owned()),
        cli,
        cli_error,
    }
}

/// Runs `hyperframes --version` (and `node --version`) with the current settings.
pub async fn test_cli(entries: &[PathBuf], settings: &AppSettings) -> CliTestResult {
    let started = Instant::now();
    let mut result = CliTestResult {
        ok: false,
        cli: None,
        version: None,
        node_path: None,
        node_version: None,
        warnings: Vec::new(),
        error: None,
        duration_ms: 0,
    };

    if let Some(node) = find_executable("node", entries) {
        result.node_path = Some(node.to_string_lossy().into_owned());
        let mut cmd = Command::new(&node);
        cmd.arg("--version");
        if let Ok(path_value) = std::env::join_paths(entries) {
            cmd.env("PATH", path_value);
        }
        hide_console_window(&mut cmd);
        if let Ok(out) = run_with_timeout(cmd, Duration::from_secs(10)).await {
            result.node_version = extract_version(&out.stdout);
        }
        match result.node_version.as_deref().and_then(parse_semver) {
            Some((major, minor, _)) if (major, minor) < MIN_NODE_VERSION => {
                result.warnings.push(format!(
                    "Node.js {}.{}+ is required by the HyperFrames CLI; found {major}.{minor}.",
                    MIN_NODE_VERSION.0, MIN_NODE_VERSION.1
                ));
            }
            _ => {}
        }
    } else {
        result.warnings.push(
            "`node` was not found on PATH. Set the Node bin directory in Settings.".to_string(),
        );
    }

    let cli = match resolve_cli(entries, settings) {
        Ok(cli) => cli,
        Err(err) => {
            result.error = Some(err.to_string());
            result.duration_ms = started.elapsed().as_millis() as u64;
            return result;
        }
    };
    if cli.kind == CliLaunchKind::Npx {
        result.warnings.push(
            "Using the npx fallback: the first run downloads the CLI and every start is slower. \
             A global install is recommended."
                .to_string(),
        );
    }

    // npx may need to download the package on first use.
    let timeout = match cli.kind {
        CliLaunchKind::Npx => Duration::from_secs(180),
        CliLaunchKind::Direct => Duration::from_secs(30),
    };
    let outcome = match cli_command(&cli, &["--version".to_string()], entries) {
        Ok(cmd) => run_with_timeout(cmd, timeout).await,
        Err(err) => Err(err),
    };
    match outcome {
        Ok(out) if out.success => match extract_version(&out.stdout) {
            Some(version) => {
                result.ok = true;
                result.version = Some(version);
            }
            None => {
                result.error = Some(format!(
                    "the CLI ran but printed no version: {}",
                    tail(&out.stdout, 3)
                ));
            }
        },
        Ok(out) => {
            let detail = if out.stderr.trim().is_empty() {
                tail(&out.stdout, 5)
            } else {
                tail(&out.stderr, 5)
            };
            result.error = Some(format!(
                "`--version` exited with code {}: {detail}",
                out.code.map_or_else(|| "unknown".to_string(), |c| c.to_string())
            ));
        }
        Err(err) => result.error = Some(err.to_string()),
    }
    result.cli = Some(cli);
    result.duration_ms = started.elapsed().as_millis() as u64;
    result
}

struct CapturedOutput {
    success: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

async fn run_with_timeout(mut cmd: Command, timeout: Duration) -> AppResult<CapturedOutput> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(timeout, cmd.output())
        .await
        .map_err(|_| AppError::Process(format!("timed out after {}s", timeout.as_secs())))?
        .map_err(|err| AppError::Process(format!("failed to start: {err}")))?;
    Ok(CapturedOutput {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

// ---------------------------------------------------------------------------
// Small utilities
// ---------------------------------------------------------------------------

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn dedupe(entries: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter(|entry| seen.insert(entry.clone()))
        .collect()
}

fn parse_semver(text: &str) -> Option<(u64, u64, u64)> {
    let caps = SEMVER_RE.as_ref()?.captures(text)?;
    Some((
        caps.get(1)?.as_str().parse().ok()?,
        caps.get(2)?.as_str().parse().ok()?,
        caps.get(3)?.as_str().parse().ok()?,
    ))
}

/// Extracts the last semver-looking token from command output (e.g. `0.10.15`).
fn extract_version(output: &str) -> Option<String> {
    let re = SEMVER_RE.as_ref()?;
    output
        .lines()
        .rev()
        .find_map(|line| re.find(line).map(|m| m.as_str().trim_start_matches('v').to_string()))
}

fn tail(text: &str, lines: usize) -> String {
    let collected: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect();
    let start = collected.len().saturating_sub(lines);
    collected[start..].join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_versions() {
        assert_eq!(extract_version("0.10.15\n").as_deref(), Some("0.10.15"));
        assert_eq!(extract_version("v24.11.0").as_deref(), Some("24.11.0"));
        assert_eq!(extract_version("no version here"), None);
    }

    #[test]
    fn parses_semver() {
        assert_eq!(parse_semver("v22.19.0"), Some((22, 19, 0)));
        assert!(parse_semver("v22.18.1").is_some_and(|(a, b, _)| (a, b) < MIN_NODE_VERSION));
    }

    /// Diagnostic: prints the resolved environment and runs `--version`.
    /// Run with `cargo test -- --ignored --nocapture resolves_real_environment`.
    #[tokio::test]
    #[ignore]
    async fn resolves_real_environment() {
        let resolver = EnvResolver::new();
        let settings = AppSettings::default();
        let info = environment_info(&resolver, &settings).await;
        println!("inherited PATH: {:?}", std::env::var("PATH"));
        println!("{info:#?}");
        let entries = resolver.effective_path(&settings).await;
        println!("{:#?}", test_cli(&entries, &settings).await);
    }

    #[test]
    fn dedupes_preserving_order() {
        let input = vec![
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/a"),
        ];
        assert_eq!(dedupe(input), vec![PathBuf::from("/a"), PathBuf::from("/b")]);
    }
}
