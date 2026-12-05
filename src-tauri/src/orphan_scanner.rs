//! Detection and termination of `hyperframes` processes not managed by the app
//! (e.g. `hyperframes preview --background` started by an AI coding agent, or
//! trees left behind by a crash).
//!
//! Matching is token based, never a plain substring search: unrelated processes
//! often carry "hyperframes" inside a path argument (an IDE opened on this very
//! repository, the app's own `hyperframes-control` binary, ...). A process counts
//! as HyperFrames when one of its arguments
//!
//! * is the CLI entry point (`hyperframes`, `.bin/hyperframes`, `hyperframes.cmd`),
//! * is a package spec run through npx / npm exec / pnpm dlx (`hyperframes@latest`),
//! * is a script inside the package (`node_modules/hyperframes/dist/warmCheck.js`),
//! * or its executable is the headless Chrome from HyperFrames' cache.
//!
//! Matches are grouped into trees: a matched process whose ancestor also matched
//! is folded into that ancestor, so `npm exec → node hyperframes → chrome` shows up
//! as one orphan.

use crate::models::{
    OrphanKillFailure, OrphanKillReport, OrphanProcess, OrphanRole, OrphanTarget, Project,
};
use crate::process_tree::{self, KillTarget};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, UpdateKind};

const MAX_COMMAND_LEN: usize = 400;
const ORPHAN_KILL_GRACE: Duration = Duration::from_secs(4);

/// Result of classifying one process command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub role: OrphanRole,
    pub subcommand: Option<String>,
    pub port: Option<u16>,
}

// ---------------------------------------------------------------------------
// Classification (pure, unit tested)
// ---------------------------------------------------------------------------

fn normalize(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

/// File name without directories and a trailing `.js` / `.cmd` / `.exe` ...
fn stem(path: &str) -> String {
    let normalized = normalize(path);
    let name = normalized.rsplit('/').next().unwrap_or("");
    for ext in [".cmd", ".exe", ".ps1", ".mjs", ".cjs", ".js", ".bat"] {
        if let Some(stripped) = name.strip_suffix(ext) {
            return stripped.to_string();
        }
    }
    name.to_string()
}

fn is_hyperframes_browser(path: &str) -> bool {
    let normalized = normalize(path);
    normalized.contains("/.cache/hyperframes/") || normalized.contains("/hyperframes/chrome/")
}

/// Splits arguments that pack a whole command line (`cmd /c "hyperframes preview"`).
fn tokenize(args: &[String]) -> Vec<String> {
    args.iter()
        .flat_map(|arg| {
            arg.split_whitespace()
                .map(|t| t.trim_matches(|c| c == '"' || c == '\'').to_string())
                .collect::<Vec<_>>()
        })
        .filter(|t| !t.is_empty())
        .collect()
}

/// Classifies a process by its executable path and arguments.
pub fn classify(exe: Option<&str>, args: &[String]) -> Option<Classification> {
    let tokens = tokenize(args);
    let first = tokens.first().map(String::as_str).or(exe).unwrap_or("");
    if exe.is_some_and(is_hyperframes_browser) || is_hyperframes_browser(first) {
        return Some(Classification {
            role: OrphanRole::Browser,
            subcommand: None,
            port: None,
        });
    }

    let entry = tokens.iter().enumerate().position(|(index, token)| {
        let normalized = normalize(token);
        let looks_like_entry = normalized.contains("node_modules/hyperframes/")
            || normalized.starts_with("hyperframes@")
            || stem(token) == "hyperframes";
        looks_like_entry && is_entry_position(&tokens, index)
    })?;

    let entry_token = normalize(&tokens[entry]);
    if entry_token.contains("node_modules/hyperframes/") {
        match stem(&entry_token).as_str() {
            "warmcheck" => {
                return Some(Classification {
                    role: OrphanRole::WarmCheck,
                    subcommand: Some("check".into()),
                    port: None,
                });
            }
            "hyperframes" | "cli" | "index" => {}
            _ => {
                return Some(Classification {
                    role: OrphanRole::Helper,
                    subcommand: None,
                    port: None,
                });
            }
        }
    }

    let rest = &tokens[entry + 1..];
    let subcommand = rest
        .iter()
        .find(|t| !t.starts_with('-'))
        .map(|t| t.to_ascii_lowercase());
    let role = match subcommand.as_deref() {
        Some("preview" | "play" | "present") => OrphanRole::Preview,
        Some("check" | "validate" | "lint" | "inspect" | "layout") => OrphanRole::Check,
        Some("render") => OrphanRole::Render,
        _ => OrphanRole::Other,
    };
    let port = if role == OrphanRole::Preview {
        parse_port(rest)
    } else {
        None
    };
    Some(Classification {
        role,
        subcommand,
        port,
    })
}

/// A token is only a CLI entry point when it is the program itself or follows a
/// launcher (`node`, `npx`, `npm exec`, `pnpm dlx`, `cmd /c`, `sh -c`, ...), so
/// `grep hyperframes .` or `vim hyperframes.md` never match.
fn is_entry_position(tokens: &[String], index: usize) -> bool {
    if index == 0 {
        return true;
    }
    let previous = tokens[..index]
        .iter()
        .rev()
        .find(|t| !t.starts_with('-') || t.as_str() == "-c");
    let Some(previous) = previous else {
        return false;
    };
    let raw = previous.to_ascii_lowercase();
    if matches!(raw.as_str(), "/c" | "/k" | "-c") {
        return true;
    }
    matches!(
        stem(previous).as_str(),
        "node" | "nodejs" | "bun" | "deno" | "tsx" | "npx" | "npx-cli" | "pnpx" | "bunx" | "exec" | "dlx" | "x"
    )
}

fn parse_port(tokens: &[String]) -> Option<u16> {
    tokens.iter().enumerate().find_map(|(i, token)| {
        if let Some(value) = token.strip_prefix("--port=") {
            return value.parse().ok();
        }
        (token == "--port")
            .then(|| tokens.get(i + 1)?.parse().ok())
            .flatten()
    })
}

// ---------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------

struct Candidate {
    pid: u32,
    parent: Option<u32>,
    start_time: u64,
    memory: u64,
    classification: Option<Classification>,
    command: String,
}

/// Scans the OS process table for unmanaged HyperFrames process trees.
///
/// Every descendant of the app itself is excluded (managed runs are our children),
/// as are the trees rooted at `extra_excluded` PIDs.
pub fn scan(projects: &[Project], extra_excluded: &[u32]) -> Vec<OrphanProcess> {
    let Some(mut system) = process_tree::new_system() else {
        return Vec::new();
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_memory(),
    );

    let mut candidates: HashMap<u32, Candidate> = HashMap::new();
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, process) in system.processes() {
        if process.thread_kind().is_some() {
            continue; // Linux threads show up as processes.
        }
        let pid = pid.as_u32();
        let parent = process.parent().map(|p| p.as_u32());
        if let Some(parent) = parent {
            children.entry(parent).or_default().push(pid);
        }
        let args: Vec<String> = process
            .cmd()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let exe = process.exe().map(|p| p.to_string_lossy().into_owned());
        let classification = classify(exe.as_deref(), &args);
        let command = if args.is_empty() {
            exe.clone()
                .unwrap_or_else(|| process.name().to_string_lossy().into_owned())
        } else {
            args.join(" ")
        };
        candidates.insert(
            pid,
            Candidate {
                pid,
                parent,
                start_time: process.start_time(),
                memory: process.memory(),
                classification,
                command,
            },
        );
    }

    // Exclude the app's own tree and any explicitly managed trees.
    let mut excluded: HashSet<u32> = HashSet::new();
    let mut stack: Vec<u32> = vec![std::process::id()];
    stack.extend_from_slice(extra_excluded);
    while let Some(pid) = stack.pop() {
        if excluded.insert(pid) {
            if let Some(kids) = children.get(&pid) {
                stack.extend(kids.iter().copied());
            }
        }
    }

    let matched: HashSet<u32> = candidates
        .values()
        .filter(|c| c.classification.is_some() && !excluded.contains(&c.pid))
        .map(|c| c.pid)
        .collect();

    // Roots: matched processes without a matched ancestor.
    let has_matched_ancestor = |pid: u32| -> bool {
        let mut current = candidates.get(&pid).and_then(|c| c.parent);
        let mut hops = 0;
        while let Some(parent) = current {
            if hops > 512 || parent <= 1 {
                return false;
            }
            if matched.contains(&parent) {
                return true;
            }
            current = candidates.get(&parent).and_then(|c| c.parent);
            hops += 1;
        }
        false
    };
    let mut roots: Vec<u32> = matched
        .iter()
        .copied()
        .filter(|&pid| !has_matched_ancestor(pid))
        .collect();
    roots.sort_unstable();

    // Working directories, only for the roots (cheaper than for every process).
    let root_pids: Vec<Pid> = roots.iter().map(|&p| Pid::from_u32(p)).collect();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&root_pids),
        false,
        ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always),
    );

    roots
        .into_iter()
        .filter_map(|pid| {
            let root = candidates.get(&pid)?;
            let classification = root.classification.clone()?;
            let tree = descendants(pid, &children);
            let memory_bytes = tree
                .iter()
                .filter_map(|p| candidates.get(p))
                .map(|c| c.memory)
                .sum();
            let cwd = system
                .process(Pid::from_u32(pid))
                .and_then(|p| p.cwd())
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty());
            let project = cwd.as_deref().and_then(|dir| match_project(dir, projects));
            let url = match (classification.port, &cwd) {
                (Some(port), Some(dir)) => Some(match Path::new(dir).file_name() {
                    Some(name) => format!("http://localhost:{port}/#project/{}", name.to_string_lossy()),
                    None => format!("http://localhost:{port}"),
                }),
                (Some(port), None) => Some(format!("http://localhost:{port}")),
                _ => None,
            };
            Some(OrphanProcess {
                pid,
                start_time: root.start_time,
                auto_exits: matches!(classification.role, OrphanRole::WarmCheck | OrphanRole::Helper),
                role: classification.role,
                subcommand: classification.subcommand,
                command: truncate(&root.command, MAX_COMMAND_LEN),
                cwd,
                port: classification.port,
                url,
                project_id: project.map(|p| p.id.clone()),
                process_count: tree.len(),
                memory_bytes,
            })
        })
        .collect()
}

fn descendants(root: u32, children: &HashMap<u32, Vec<u32>>) -> Vec<u32> {
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        if seen.insert(pid) {
            if let Some(kids) = children.get(&pid) {
                stack.extend(kids.iter().copied());
            }
        }
    }
    seen.into_iter().collect()
}

fn match_project<'a>(dir: &str, projects: &'a [Project]) -> Option<&'a Project> {
    let canonical = std::fs::canonicalize(dir)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| dir.to_string());
    projects
        .iter()
        .find(|p| p.path == canonical || p.path == dir)
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}…")
}

// ---------------------------------------------------------------------------
// Killing
// ---------------------------------------------------------------------------

/// Kills orphan trees. Each target is re-validated against a fresh scan (same PID
/// *and* start time) so the IPC surface can never be used to kill arbitrary
/// processes or a recycled PID.
pub async fn kill(
    targets: Vec<OrphanTarget>,
    projects: Vec<Project>,
    managed: Vec<u32>,
) -> OrphanKillReport {
    let current = tokio::task::spawn_blocking(move || scan(&projects, &managed))
        .await
        .unwrap_or_default();

    let mut report = OrphanKillReport::default();
    let mut tasks = tokio::task::JoinSet::new();
    for target in targets {
        let valid = current
            .iter()
            .any(|o| o.pid == target.pid && o.start_time == target.start_time);
        if !valid {
            report.failed.push(OrphanKillFailure {
                pid: target.pid,
                reason: "no longer running (or no longer an orphan)".into(),
            });
            continue;
        }
        tasks.spawn(async move {
            let outcome =
                process_tree::terminate_tree(KillTarget::pid(target.pid), ORPHAN_KILL_GRACE, None).await;
            (target.pid, outcome)
        });
    }
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok((pid, outcome)) if outcome.survivors.is_empty() => report.killed.push(pid),
            Ok((pid, outcome)) => report.failed.push(OrphanKillFailure {
                pid,
                reason: format!("processes survived: {:?}", outcome.survivors),
            }),
            Err(err) => report.failed.push(OrphanKillFailure {
                pid: 0,
                reason: format!("kill task failed: {err}"),
            }),
        }
    }
    report.killed.sort_unstable();
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn classifies_cli_invocations() {
        let bg = classify(
            None,
            &args(&[
                "/Users/u/.nvm/versions/node/v24/bin/node",
                "/Users/u/.npm/_npx/0809/node_modules/.bin/hyperframes",
                "preview",
                "--port",
                "3395",
                "--foreground",
            ]),
        )
        .expect("background preview");
        assert_eq!(bg.role, OrphanRole::Preview);
        assert_eq!(bg.port, Some(3395));

        let npx = classify(None, &args(&["npm", "exec", "hyperframes@latest", "render", "-o", "x.mp4"]))
            .expect("npm exec");
        assert_eq!(npx.role, OrphanRole::Render);

        let windows = classify(
            Some(r"C:\Windows\System32\cmd.exe"),
            &args(&[r"C:\Windows\System32\cmd.exe", "/d", "/s", "/c", "\"hyperframes.cmd check --json\""]),
        )
        .expect("cmd wrapper");
        assert_eq!(windows.role, OrphanRole::Check);

        let port_eq = classify(None, &args(&["hyperframes", "preview", "--port=4000"])).expect("eq");
        assert_eq!(port_eq.port, Some(4000));
    }

    #[test]
    fn classifies_package_scripts_and_browser() {
        let warm = classify(
            None,
            &args(&["node", "/x/node_modules/hyperframes/dist/warmCheck.js", "300000", "--no-cache"]),
        )
        .expect("warm check");
        assert_eq!(warm.role, OrphanRole::WarmCheck);

        let worker = classify(
            None,
            &args(&["node", "/x/node_modules/hyperframes/dist/backgroundChecksWorker.js", "/p"]),
        )
        .expect("worker");
        assert_eq!(worker.role, OrphanRole::Helper);

        let chrome = classify(
            Some("/Users/u/.cache/hyperframes/chrome/chrome-headless-shell/mac/chrome-headless-shell"),
            &args(&["/Users/u/.cache/hyperframes/chrome/chrome-headless-shell/mac/chrome-headless-shell"]),
        )
        .expect("browser");
        assert_eq!(chrome.role, OrphanRole::Browser);
    }

    #[test]
    fn ignores_lookalikes() {
        // An IDE opened on this repository.
        assert_eq!(
            classify(None, &args(&["/bin/agy", "--hub", "--add-dir=/Users/u/dev/hyperframes-control"])),
            None
        );
        // The app itself and its dev server.
        assert_eq!(classify(None, &args(&["target/debug/hyperframes-control"])), None);
        assert_eq!(
            classify(
                None,
                &args(&["node", "/Users/u/dev/hyperframes-control/node_modules/.bin/../vite/bin/vite.js"])
            ),
            None
        );
        // Mentions in free text are not entry points.
        assert_eq!(classify(None, &args(&["grep", "-r", "hyperframes-cli", "."])), None);
        assert_eq!(classify(None, &args(&["grep", "hyperframes", "."])), None);
        assert_eq!(classify(None, &args(&["vim", "notes/hyperframes.md"])), None);
    }

    /// Kills every orphan preview found on this machine and verifies its port closes.
    /// Destructive on purpose: run only when the orphans are disposable test servers.
    /// `cargo test -- --ignored --nocapture kill_live_orphan_previews`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn kill_live_orphan_previews() {
        use std::net::{TcpStream, ToSocketAddrs};
        let previews: Vec<OrphanProcess> = scan(&[], &[])
            .into_iter()
            .filter(|o| o.role == OrphanRole::Preview)
            .collect();
        assert!(!previews.is_empty(), "start a background preview first");
        let targets = previews
            .iter()
            .map(|o| OrphanTarget { pid: o.pid, start_time: o.start_time })
            .collect();
        // A stale target (wrong start time) must be refused.
        let mut with_stale: Vec<OrphanTarget> = targets;
        with_stale.push(OrphanTarget { pid: previews[0].pid, start_time: 1 });
        let report = kill(with_stale, Vec::new(), Vec::new()).await;
        println!("{report:?}");
        assert_eq!(report.killed.len(), previews.len());
        assert_eq!(report.failed.len(), 1, "stale target must be refused");
        for orphan in &previews {
            if let Some(port) = orphan.port {
                let open = ("localhost", port)
                    .to_socket_addrs()
                    .map(|mut a| a.any(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()))
                    .unwrap_or(false);
                assert!(!open, "port {port} still open");
            }
        }
        assert!(scan(&[], &[]).iter().all(|o| o.role != OrphanRole::Preview));
    }

    /// Run with `cargo test -- --ignored --nocapture scan_live_system`.
    #[test]
    #[ignore]
    fn scan_live_system() {
        for orphan in scan(&[], &[]) {
            println!("{orphan:#?}");
        }
    }
}
