//! "Open with…": opens a project folder in an editor, a terminal or Claude Code.
//!
//! Only installed apps are offered. Detection is cheap (bundle paths on macOS,
//! PATH lookups elsewhere) so the list can be rebuilt whenever the menu opens.
//! The file manager is handled by the caller through the opener plugin.

use crate::env_resolver::{find_executable, hide_console_window};
use crate::models::{AppError, AppResult, OpenTarget, OpenTargetKind};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// Id of the file-manager target (Finder / File Explorer / Files).
pub const FILES_TARGET: &str = "files";
/// A launcher that is still running after this is a detached app: leave it be.
const LAUNCH_GRACE: Duration = Duration::from_secs(5);

/// Editors probed on every platform: (id, label, macOS app bundle, CLI name).
const EDITORS: &[(&str, &str, &str, &str)] = &[
    ("vscode", "VS Code", "Visual Studio Code.app", "code"),
    ("cursor", "Cursor", "Cursor.app", "cursor"),
    ("windsurf", "Windsurf", "Windsurf.app", "windsurf"),
    ("zed", "Zed", "Zed.app", "zed"),
];

/// The targets available on this machine, file manager first.
pub fn available(entries: &[PathBuf]) -> Vec<OpenTarget> {
    let target = |id: &str, label: &str, kind| OpenTarget {
        id: id.to_string(),
        label: label.to_string(),
        kind,
    };
    let files_label = if cfg!(target_os = "macos") {
        "Finder"
    } else if cfg!(windows) {
        "File Explorer"
    } else {
        "Files"
    };
    let mut targets = vec![target(FILES_TARGET, files_label, OpenTargetKind::Files)];
    for (id, label, _, _) in EDITORS {
        if editor_launcher(id, entries).is_some() {
            targets.push(target(id, label, OpenTargetKind::Editor));
        }
    }
    for (id, label) in terminals(entries) {
        targets.push(target(id, label, OpenTargetKind::Terminal));
    }
    if claude_binary(entries).is_some() && default_terminal(entries).is_some() {
        targets.push(target("claude", "Claude Code", OpenTargetKind::Agent));
    }
    targets
}

/// Opens `dir` with the target `id` (anything but [`FILES_TARGET`]).
pub async fn open(id: &str, dir: &Path, entries: &[PathBuf]) -> AppResult<()> {
    if !dir.is_dir() {
        return Err(AppError::InvalidPath(format!("the folder no longer exists: {}", dir.display())));
    }
    let unavailable = || AppError::InvalidInput(format!("\"{id}\" is not available on this computer"));
    let cmd = if let Some(launcher) = editor_launcher(id, entries) {
        launcher.command(dir)?
    } else if id == "claude" {
        let claude = claude_binary(entries).ok_or_else(unavailable)?;
        let terminal = default_terminal(entries).ok_or_else(unavailable)?;
        terminal_command(terminal, dir, Some(&claude), entries)?
    } else if terminals(entries).iter().any(|(t, _)| *t == id) {
        terminal_command(id, dir, None, entries)?
    } else {
        return Err(unavailable());
    };
    launch(cmd, id).await
}

/// Spawns the launcher and reports a quick failure (e.g. `open -a` with a missing
/// app). Launchers that keep running (Linux terminals) are reaped in the background.
async fn launch(mut cmd: Command, id: &str) -> AppResult<()> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    hide_console_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|err| AppError::Process(format!("could not open {id}: {err}")))?;
    match tokio::time::timeout(LAUNCH_GRACE, child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                use tokio::io::AsyncReadExt;
                let _ = pipe.read_to_string(&mut stderr).await;
            }
            let reason = stderr.trim();
            Err(AppError::Process(format!(
                "could not open {id} ({status}){}",
                if reason.is_empty() { String::new() } else { format!(": {reason}") }
            )))
        }
        Ok(Err(err)) => Err(AppError::Process(format!("could not open {id}: {err}"))),
        Err(_) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Editors
// ---------------------------------------------------------------------------

enum EditorLauncher {
    /// macOS: `open -a <bundle> <dir>`.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MacApp(PathBuf),
    /// The editor's CLI (`code <dir>`).
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Cli(PathBuf),
}

impl EditorLauncher {
    fn command(&self, dir: &Path) -> AppResult<Command> {
        match self {
            EditorLauncher::MacApp(bundle) => {
                let mut cmd = Command::new("/usr/bin/open");
                cmd.arg("-a").arg(bundle).arg(dir);
                Ok(cmd)
            }
            EditorLauncher::Cli(cli) => cli_command(cli, dir),
        }
    }
}

fn editor_launcher(id: &str, entries: &[PathBuf]) -> Option<EditorLauncher> {
    let (_, _, bundle, cli) = EDITORS.iter().find(|(editor, ..)| *editor == id)?;
    #[cfg(target_os = "macos")]
    {
        let _ = (cli, entries);
        mac_app(bundle).map(EditorLauncher::MacApp)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bundle;
        find_executable(cli, entries).map(EditorLauncher::Cli)
    }
}

/// `code.cmd` and friends need cmd.exe on Windows.
#[cfg(windows)]
fn cli_command(cli: &Path, dir: &Path) -> AppResult<Command> {
    let cli = no_quotes(cli)?;
    let dir = no_quotes(dir)?;
    let mut cmd = Command::new("cmd.exe");
    // cmd /C strips the outer quotes: `""C:\…\code.cmd" "C:\dir""`.
    cmd.raw_arg(format!("/D /C \"\"{cli}\" \"{dir}\"\""));
    Ok(cmd)
}

#[cfg(not(windows))]
fn cli_command(cli: &Path, dir: &Path) -> AppResult<Command> {
    let mut cmd = Command::new(cli);
    cmd.arg(dir);
    Ok(cmd)
}

// ---------------------------------------------------------------------------
// Terminals & Claude Code
// ---------------------------------------------------------------------------

/// Terminal targets available here: (id, label).
fn terminals(entries: &[PathBuf]) -> Vec<(&'static str, &'static str)> {
    let mut found = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let _ = entries;
        found.push(("terminal", "Terminal"));
        if mac_app("iTerm.app").is_some() {
            found.push(("iterm", "iTerm"));
        }
    }
    #[cfg(windows)]
    {
        if find_executable("wt", entries).is_some() {
            found.push(("terminal", "Windows Terminal"));
        } else {
            found.push(("terminal", "Command Prompt"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if linux_terminal(entries).is_some() {
            found.push(("terminal", "Terminal"));
        }
    }
    found
}

/// The terminal Claude Code is started in.
fn default_terminal(entries: &[PathBuf]) -> Option<&'static str> {
    terminals(entries).first().map(|(id, _)| *id)
}

/// The `claude` CLI: on PATH, or where its native installer puts it.
fn claude_binary(entries: &[PathBuf]) -> Option<PathBuf> {
    if let Some(found) = find_executable("claude", entries) {
        return Some(found);
    }
    let home = home_dir()?;
    [".claude/local/claude", ".local/bin/claude"]
        .iter()
        .map(|rel| home.join(rel))
        .find(|path| path.is_file())
}

/// A command opening a terminal in `dir`, running `program` there when given.
#[cfg(target_os = "macos")]
fn terminal_command(terminal: &str, dir: &Path, program: Option<&Path>, entries: &[PathBuf]) -> AppResult<Command> {
    let app = if terminal == "iterm" { "iTerm" } else { "Terminal" };
    let mut cmd = Command::new("/usr/bin/open");
    cmd.arg("-a").arg(app);
    match program {
        None => {
            cmd.arg(dir);
        }
        Some(program) => {
            // Terminals run `.command` files: no Apple Events permission needed.
            cmd.arg(write_command_script(dir, program, entries)?);
        }
    }
    Ok(cmd)
}

#[cfg(windows)]
fn terminal_command(_terminal: &str, dir: &Path, program: Option<&Path>, entries: &[PathBuf]) -> AppResult<Command> {
    let dir = no_quotes(dir)?;
    let program = program.map(no_quotes).transpose()?;
    if let Some(wt) = find_executable("wt", entries) {
        let mut cmd = Command::new(wt);
        cmd.arg("-d").arg(&dir);
        if let Some(program) = program {
            cmd.arg("cmd.exe").arg("/K").arg(program);
        }
        return Ok(cmd);
    }
    let mut cmd = Command::new("cmd.exe");
    let run = program.map_or_else(|| "cmd.exe".to_string(), |p| format!("cmd.exe /K \"{p}\""));
    cmd.raw_arg(format!("/D /C start \"\" /D \"{dir}\" {run}"));
    Ok(cmd)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn terminal_command(_terminal: &str, dir: &Path, program: Option<&Path>, entries: &[PathBuf]) -> AppResult<Command> {
    let terminal = linux_terminal(entries)
        .ok_or_else(|| AppError::InvalidInput("no terminal emulator found".to_string()))?;
    let name = terminal
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut cmd = Command::new(&terminal);
    cmd.current_dir(dir);
    if let Some(program) = program {
        match name.as_str() {
            "gnome-terminal" => cmd.arg("--").arg(program),
            "kitty" => cmd.arg(program),
            _ => cmd.arg("-e").arg(program),
        };
    }
    Ok(cmd)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_terminal(entries: &[PathBuf]) -> Option<PathBuf> {
    [
        "x-terminal-emulator",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "kitty",
        "alacritty",
        "xterm",
    ]
    .iter()
    .find_map(|name| find_executable(name, entries))
}

/// Writes a one-off `.command` script that starts `program` in `dir` and then
/// leaves an interactive shell open. The script deletes itself when it runs.
#[cfg(target_os = "macos")]
fn write_command_script(dir: &Path, program: &Path, entries: &[PathBuf]) -> AppResult<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path_value = std::env::join_paths(entries).map_err(|err| AppError::InvalidPath(err.to_string()))?;
    let script = format!(
        "#!/bin/sh\nrm -f \"$0\"\nexport PATH={path}\ncd {dir} || exit 1\nclear\n{program}\nexec \"${{SHELL:-/bin/zsh}}\" -l\n",
        path = shell_quote(&path_value.to_string_lossy()),
        dir = shell_quote(&dir.to_string_lossy()),
        program = shell_quote(&program.to_string_lossy()),
    );
    let file = std::env::temp_dir().join(format!("hfc-open-{}.command", uuid::Uuid::new_v4()));
    std::fs::write(&file, script)?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))?;
    Ok(file)
}

/// Single-quotes a value for `/bin/sh`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Windows paths cannot contain `"`; refusing them keeps the cmd.exe lines sound.
#[cfg(windows)]
fn no_quotes(path: &Path) -> AppResult<String> {
    let text = path.to_string_lossy().into_owned();
    if text.contains('"') {
        return Err(AppError::InvalidPath(format!("unsupported path: {text}")));
    }
    Ok(text)
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// An app bundle in /Applications, ~/Applications or the system folders.
#[cfg(target_os = "macos")]
fn mac_app(bundle: &str) -> Option<PathBuf> {
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/Applications/Utilities"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Applications/Utilities"),
    ];
    if let Some(home) = home_dir() {
        roots.push(home.join("Applications"));
    }
    roots.into_iter().map(|root| root.join(bundle)).find(|path| path.is_dir())
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_for_the_shell() {
        assert_eq!(shell_quote("/Users/demo/My Videos"), "'/Users/demo/My Videos'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn always_offers_the_file_manager_first() {
        let targets = available(&[]);
        assert_eq!(targets.first().map(|t| t.id.as_str()), Some(FILES_TARGET));
        assert!(targets.iter().all(|t| !t.label.is_empty()));
    }

    #[tokio::test]
    async fn rejects_unknown_targets_and_missing_folders() {
        let dir = std::env::temp_dir();
        assert!(open("notepad-9000", &dir, &[]).await.is_err());
        assert!(open("vscode", Path::new("/definitely/not/here"), &[]).await.is_err());
    }

    /// Lists what this machine offers: `cargo test -- --ignored --nocapture lists_real_targets`
    #[tokio::test]
    #[ignore]
    async fn lists_real_targets() {
        let resolver = crate::env_resolver::EnvResolver::default();
        let entries = resolver.effective_path(&crate::models::AppSettings::default()).await;
        for target in available(&entries) {
            println!("{:?} {} ({})", target.kind, target.label, target.id);
        }
        println!("claude: {:?}", claude_binary(&entries));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn writes_a_self_deleting_command_script() {
        let dir = std::env::temp_dir();
        let script = write_command_script(&dir, Path::new("/usr/local/bin/claude"), &[PathBuf::from("/usr/bin")])
            .expect("script");
        let text = std::fs::read_to_string(&script).expect("read");
        assert!(text.starts_with("#!/bin/sh\nrm -f \"$0\"\n"));
        assert!(text.contains("export PATH='/usr/bin'"));
        assert!(text.contains("'/usr/local/bin/claude'"));
        let _ = std::fs::remove_file(script);
    }
}
