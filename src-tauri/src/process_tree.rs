//! Cross-platform process-tree inspection and termination.
//!
//! `hyperframes preview` spawns children (Node dev server, watchers, Chromium).
//! Killing only the parent PID leaves processes behind that keep ports locked, so:
//!
//! * The full descendant tree is snapshotted (PID + start time) **before** any
//!   signal is sent, because descendants are re-parented once their parent dies
//!   and some (e.g. Chromium launched by puppeteer) live in their own process group.
//! * Unix: `SIGTERM` to the process group (or the root PID), wait for a grace
//!   period, then `SIGKILL` the group and every surviving descendant.
//! * Windows: `taskkill /PID <pid> /T /F`, then terminate the Job Object the
//!   process was assigned to, then kill any surviving descendant.
//!
//! PIDs are matched together with their start time so a recycled PID is never
//! signalled by mistake.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::watch;

#[cfg(windows)]
pub use windows_job::JobObject;

/// A process identified by PID *and* start time (guards against PID reuse).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start_time: u64,
}

/// What to terminate.
#[derive(Debug, Clone)]
pub struct KillTarget {
    pub root_pid: u32,
    /// Unix process group to signal. `None` = detect it: the root's group is used
    /// when the root is a group leader (and not the app's own group).
    #[cfg_attr(windows, allow(dead_code))]
    pub process_group: Option<u32>,
    /// Windows Job Object the root was assigned to.
    #[cfg(windows)]
    pub job: Option<std::sync::Arc<JobObject>>,
}

impl KillTarget {
    pub fn pid(root_pid: u32) -> Self {
        Self {
            root_pid,
            process_group: None,
            #[cfg(windows)]
            job: None,
        }
    }
}

/// Summary of a termination attempt.
#[derive(Debug, Clone, Default)]
pub struct TerminateReport {
    /// Everything exited during the graceful phase.
    pub graceful: bool,
    /// Processes that were still alive after the forced phase.
    pub survivors: Vec<u32>,
}

// ---------------------------------------------------------------------------
// Inspection
// ---------------------------------------------------------------------------

/// Creates an empty process table. `System::new` can fail on exotic platforms;
/// callers then degrade to "nothing found" instead of panicking.
pub fn new_system() -> Option<System> {
    match System::new() {
        Ok(system) => Some(system),
        Err(err) => {
            eprintln!("[process_tree] cannot read the process table: {err}");
            None
        }
    }
}

/// Process table with every process (basic info only: PID, parent, start time).
pub fn refresh_all() -> Option<System> {
    let mut system = new_system()?;
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    Some(system)
}

/// Returns `root` and all of its descendants currently alive.
pub fn snapshot_tree(root: u32) -> Vec<ProcessIdentity> {
    refresh_all()
        .map(|system| collect_tree(&system, root))
        .unwrap_or_default()
}

fn collect_tree(system: &System, root: u32) -> Vec<ProcessIdentity> {
    let own_pid = std::process::id();
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, process) in system.processes() {
        if let Some(parent) = process.parent() {
            children.entry(parent.as_u32()).or_default().push(pid.as_u32());
        }
    }

    let mut result = Vec::new();
    let mut stack = vec![root];
    let mut visited = std::collections::HashSet::new();
    while let Some(pid) = stack.pop() {
        if !visited.insert(pid) || pid == own_pid || pid <= 1 {
            continue;
        }
        if let Some(process) = system.process(Pid::from_u32(pid)) {
            result.push(ProcessIdentity {
                pid,
                start_time: process.start_time(),
            });
        }
        if let Some(kids) = children.get(&pid) {
            stack.extend(kids.iter().copied());
        }
    }
    result
}

/// Filters `identities` down to those still alive (same PID and start time).
pub fn alive(identities: &[ProcessIdentity]) -> Vec<ProcessIdentity> {
    if identities.is_empty() {
        return Vec::new();
    }
    let pids: Vec<Pid> = identities.iter().map(|id| Pid::from_u32(id.pid)).collect();
    let Some(mut system) = new_system() else {
        return Vec::new();
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    identities
        .iter()
        .copied()
        .filter(|id| {
            system
                .process(Pid::from_u32(id.pid))
                .is_some_and(|p| p.start_time() == id.start_time && !is_zombie(p))
        })
        .collect()
}

fn is_zombie(process: &sysinfo::Process) -> bool {
    matches!(process.status(), sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead)
}

// ---------------------------------------------------------------------------
// Termination
// ---------------------------------------------------------------------------

/// Terminates `target` and its whole tree.
///
/// `exited` (optional) is signalled by the owner of the child handle once the root
/// has been reaped; it lets the graceful phase end as soon as possible.
pub async fn terminate_tree(
    target: KillTarget,
    grace: Duration,
    exited: Option<watch::Receiver<bool>>,
) -> TerminateReport {
    let root = target.root_pid;
    let tree = tokio::task::spawn_blocking(move || snapshot_tree(root))
        .await
        .unwrap_or_default();

    let graceful = graceful_phase(&target, &tree, grace, exited).await;
    if graceful {
        return TerminateReport {
            graceful: true,
            survivors: Vec::new(),
        };
    }

    forced_phase(&target, &tree).await;

    // Give the OS a moment to tear everything down, then report survivors.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let tree_clone = tree.clone();
        let remaining = tokio::task::spawn_blocking(move || alive(&tree_clone))
            .await
            .unwrap_or_default();
        if remaining.is_empty() || Instant::now() >= deadline {
            return TerminateReport {
                graceful: false,
                survivors: remaining.iter().map(|id| id.pid).collect(),
            };
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Polls until every process of `tree` is gone or `grace` elapses.
async fn wait_for_tree_exit(
    tree: &[ProcessIdentity],
    grace: Duration,
    mut exited: Option<watch::Receiver<bool>>,
) -> bool {
    let deadline = Instant::now() + grace;
    loop {
        let tree_clone = tree.to_vec();
        let remaining = tokio::task::spawn_blocking(move || alive(&tree_clone))
            .await
            .unwrap_or_default();
        if remaining.is_empty() {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        let step = Duration::from_millis(150).min(deadline - now);
        match exited.as_mut() {
            // Wake early when the root is reaped, then re-check the rest of the tree.
            Some(rx) if !*rx.borrow() => {
                let _ = tokio::time::timeout(step, rx.changed()).await;
            }
            _ => tokio::time::sleep(step).await,
        }
    }
}

#[cfg(unix)]
async fn graceful_phase(
    target: &KillTarget,
    tree: &[ProcessIdentity],
    grace: Duration,
    exited: Option<watch::Receiver<bool>>,
) -> bool {
    match resolve_group(target) {
        Some(pgid) => unix::signal_group(pgid, libc::SIGTERM),
        None => unix::signal_pid(target.root_pid, libc::SIGTERM),
    };
    wait_for_tree_exit(tree, grace, exited).await
}

#[cfg(unix)]
async fn forced_phase(target: &KillTarget, tree: &[ProcessIdentity]) {
    if let Some(pgid) = resolve_group(target) {
        unix::signal_group(pgid, libc::SIGKILL);
    }
    let tree_clone = tree.to_vec();
    let survivors = tokio::task::spawn_blocking(move || alive(&tree_clone))
        .await
        .unwrap_or_default();
    for id in survivors {
        unix::signal_pid(id.pid, libc::SIGKILL);
    }
}

#[cfg(unix)]
fn resolve_group(target: &KillTarget) -> Option<u32> {
    let pgid = target
        .process_group
        .or_else(|| unix::group_of(target.root_pid).filter(|&pgid| pgid == target.root_pid))?;
    unix::is_safe_group(pgid).then_some(pgid)
}

#[cfg(windows)]
async fn graceful_phase(
    target: &KillTarget,
    tree: &[ProcessIdentity],
    _grace: Duration,
    exited: Option<watch::Receiver<bool>>,
) -> bool {
    // Console processes started with CREATE_NO_WINDOW cannot receive Ctrl+C from
    // us, so the "graceful" step is a forced tree kill by taskkill; then we only
    // wait briefly for it to take effect.
    windows_kill::taskkill_tree(target.root_pid).await;
    wait_for_tree_exit(tree, Duration::from_millis(1500), exited).await
}

#[cfg(windows)]
async fn forced_phase(target: &KillTarget, tree: &[ProcessIdentity]) {
    if let Some(job) = &target.job {
        job.terminate();
    }
    let tree_clone = tree.to_vec();
    let _ = tokio::task::spawn_blocking(move || {
        let survivors = alive(&tree_clone);
        let pids: Vec<Pid> = survivors.iter().map(|id| Pid::from_u32(id.pid)).collect();
        let Some(mut system) = new_system() else {
            return;
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing(),
        );
        for id in survivors {
            if let Some(process) = system.process(Pid::from_u32(id.pid)) {
                if process.start_time() == id.start_time {
                    process.kill();
                }
            }
        }
    })
    .await;
}

/// Synchronous, no-wait hard kill used from the app's final exit hook.
pub fn kill_now(target: &KillTarget) {
    #[cfg(unix)]
    {
        if let Some(pgid) = resolve_group(target) {
            unix::signal_group(pgid, libc::SIGKILL);
        } else {
            unix::signal_pid(target.root_pid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        if let Some(job) = &target.job {
            job.terminate();
        }
        windows_kill::taskkill_tree_blocking(target.root_pid);
    }
}

// ---------------------------------------------------------------------------
// Unix helpers
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod unix {
    /// Sends `signal` to a process group. Returns whether the call succeeded.
    pub fn signal_group(pgid: u32, signal: libc::c_int) -> bool {
        if !is_safe_group(pgid) {
            return false;
        }
        // SAFETY: plain syscall; `pgid` was validated to be neither 0/1 nor our group.
        unsafe { libc::killpg(pgid as libc::pid_t, signal) == 0 }
    }

    /// Sends `signal` to one PID. Returns whether the call succeeded.
    pub fn signal_pid(pid: u32, signal: libc::c_int) -> bool {
        if pid <= 1 || pid == std::process::id() {
            return false;
        }
        // SAFETY: plain syscall on a positive PID that is not ours.
        unsafe { libc::kill(pid as libc::pid_t, signal) == 0 }
    }

    /// Process group of `pid`, if it exists.
    pub fn group_of(pid: u32) -> Option<u32> {
        // SAFETY: plain syscall.
        let pgid = unsafe { libc::getpgid(pid as libc::pid_t) };
        (pgid > 0).then_some(pgid as u32)
    }

    /// Never signal group 0/1 or the app's own group.
    pub fn is_safe_group(pgid: u32) -> bool {
        // SAFETY: plain syscall.
        let own_group = unsafe { libc::getpgrp() } as u32;
        pgid > 1 && pgid != own_group
    }
}

// ---------------------------------------------------------------------------
// Windows helpers
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod windows_kill {
    use crate::env_resolver::CREATE_NO_WINDOW;
    use std::process::Stdio;

    pub async fn taskkill_tree(pid: u32) {
        let mut cmd = tokio::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), cmd.status()).await;
    }

    pub fn taskkill_tree_blocking(pid: u32) {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

#[cfg(windows)]
mod windows_job {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };

    /// A Job Object configured with `KILL_ON_JOB_CLOSE`: every process in it is
    /// killed when the handle is closed — including when the app itself crashes.
    #[derive(Debug)]
    pub struct JobObject(HANDLE);

    // SAFETY: a job handle is a kernel object handle usable from any thread.
    unsafe impl Send for JobObject {}
    unsafe impl Sync for JobObject {}

    impl JobObject {
        pub fn new_kill_on_close() -> std::io::Result<Self> {
            // SAFETY: FFI calls with valid pointers; the handle is checked for null.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let job = JobObject(handle);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(job)
            }
        }

        /// Assigns a process (by raw handle) to the job.
        pub fn assign(&self, process: HANDLE) -> std::io::Result<()> {
            // SAFETY: both handles are valid for the duration of the call.
            let ok = unsafe { AssignProcessToJobObject(self.0, process) };
            if ok == 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        /// Kills every process in the job.
        pub fn terminate(&self) -> bool {
            // SAFETY: valid job handle.
            unsafe { TerminateJobObject(self.0, 1) != 0 }
        }
    }

    impl Drop for JobObject {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this struct and closed exactly once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_contains_self_parent_chain() {
        // Our own PID is excluded on purpose; a random high PID yields nothing.
        assert!(snapshot_tree(std::process::id()).is_empty());
        assert!(snapshot_tree(u32::MAX - 7).is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn terminates_a_process_group_with_grandchildren() {
        use std::os::unix::process::CommandExt;
        // A shell (group leader) that spawns two sleeping grandchildren.
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("sleep 60 & sleep 60 & wait")
            .process_group(0)
            .spawn()
            .expect("spawn sh");
        let pid = child.id();
        tokio::time::sleep(Duration::from_millis(300)).await;

        let tree = snapshot_tree(pid);
        assert!(tree.len() >= 3, "expected sh + 2 sleeps, got {tree:?}");
        assert_eq!(alive(&tree).len(), tree.len(), "alive() must see running processes");

        let target = KillTarget {
            root_pid: pid,
            process_group: Some(pid),
        };
        let reaper = std::thread::spawn(move || child.wait());
        let report = terminate_tree(target, Duration::from_secs(3), None).await;
        let _ = reaper.join();
        assert!(report.survivors.is_empty(), "survivors: {:?}", report.survivors);
        assert!(alive(&tree).is_empty());
    }
}
