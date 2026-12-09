//! IPC command surface exposed to the frontend.
//!
//! Commands stay thin: they pull managed state, delegate to the domain modules and
//! return typed `AppResult` values that serialize as `{ kind, message }` on error.

use crate::cli_job::LineSink;
use crate::doctor;
use crate::env_resolver::{self, EnvResolver};
use crate::launcher;
use crate::models::{
    AppError, AppResult, AppSettings, CliResolution, CliTestResult, CreateProjectRequest, DoctorReport,
    DroppedItem, EnvironmentInfo, OpenTarget, OrphanKillReport, OrphanProcess, OrphanTarget, ProcessKind,
    ProcessSnapshot, ProjectView, RenderOptions,
};
use crate::orphan_scanner;
use crate::project_creator;
use crate::process_manager::{self, ProcessManager, StartRequest};
use crate::storage::Storage;
use crate::tray;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;

// ---------------------------------------------------------------------------
// Environment & CLI
// ---------------------------------------------------------------------------

/// Returns the resolved PATH, Node and CLI. `refresh` re-queries the login shell.
#[tauri::command]
pub async fn get_environment_info(
    refresh: Option<bool>,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
) -> AppResult<EnvironmentInfo> {
    if refresh.unwrap_or(false) {
        env.refresh().await;
    }
    let settings = storage.settings();
    Ok(env_resolver::environment_info(&env, &settings).await)
}

/// Runs `hyperframes --version` with the current settings.
#[tauri::command]
pub async fn test_cli(
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
) -> AppResult<CliTestResult> {
    let settings = storage.settings();
    let entries = env.effective_path(&settings).await;
    Ok(env_resolver::test_cli(&entries, &settings).await)
}

// ---------------------------------------------------------------------------
// System check
// ---------------------------------------------------------------------------

/// Output lines of `hyperframes init` while a project is being created.
pub const EVENT_CREATE_PROGRESS: &str = "create-project-progress";
/// Output lines of `hyperframes browser ensure`.
pub const EVENT_SETUP_PROGRESS: &str = "setup-progress";

/// Forwards CLI output lines to the frontend as `event` (payload: the line).
fn progress_sink(app: &AppHandle, event: &'static str) -> LineSink {
    let app = app.clone();
    Arc::new(move |line: &str| {
        let _ = app.emit(event, line);
    })
}

/// Runs `hyperframes doctor --json`: Node.js, FFmpeg, Chrome, disk…
#[tauri::command]
pub async fn run_doctor(env: State<'_, EnvResolver>, storage: State<'_, Storage>) -> AppResult<DoctorReport> {
    let (_, path_entries, cli) = prepare_cli(&env, &storage).await?;
    doctor::run(&cli, &path_entries).await
}

/// Runs `hyperframes browser ensure`, streaming its output as `setup-progress`.
#[tauri::command]
pub async fn ensure_browser(
    app: AppHandle,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
) -> AppResult<String> {
    let (_, path_entries, cli) = prepare_cli(&env, &storage).await?;
    doctor::ensure_browser(&cli, &path_entries, Some(progress_sink(&app, EVENT_SETUP_PROGRESS))).await
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_settings(storage: State<'_, Storage>) -> AppSettings {
    storage.settings()
}

#[tauri::command]
pub fn update_settings(
    settings: AppSettings,
    storage: State<'_, Storage>,
) -> AppResult<AppSettings> {
    storage.update_settings(settings)
}

#[tauri::command]
pub fn set_active_project(
    id: Option<String>,
    app: AppHandle,
    storage: State<'_, Storage>,
) -> AppResult<()> {
    storage.set_active_project(id)?;
    tray::request_refresh(&app);
    Ok(())
}

// ---------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_projects(storage: State<'_, Storage>) -> Vec<ProjectView> {
    storage.list_projects()
}

#[tauri::command]
pub fn add_project(path: String, app: AppHandle, storage: State<'_, Storage>) -> AppResult<ProjectView> {
    let project = storage.add_project(&path)?;
    tray::request_refresh(&app);
    Ok(project)
}

/// Scaffolds a new project with `hyperframes init` in `parent_dir/name`, adds it
/// to the list and makes it the active project.
#[tauri::command]
pub async fn create_project(
    request: CreateProjectRequest,
    app: AppHandle,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
) -> AppResult<ProjectView> {
    let prepared = project_creator::prepare(&request)?;
    let (_, path_entries, cli) = prepare_cli(&env, &storage).await?;
    let progress = progress_sink(&app, EVENT_CREATE_PROGRESS);
    project_creator::run(&prepared, &cli, &path_entries, Some(progress)).await?;
    let project = storage.add_project(&prepared.target.to_string_lossy())?;
    storage.set_active_project(Some(project.project.id.clone()))?;
    let project = storage.touch_project(&project.project.id)?;
    tray::request_refresh(&app);
    Ok(project)
}

#[tauri::command]
pub fn rename_project(
    id: String,
    name: String,
    app: AppHandle,
    storage: State<'_, Storage>,
) -> AppResult<ProjectView> {
    let project = storage.rename_project(&id, &name)?;
    tray::request_refresh(&app);
    Ok(project)
}

#[tauri::command]
pub fn set_project_port(
    id: String,
    port: Option<u16>,
    storage: State<'_, Storage>,
) -> AppResult<ProjectView> {
    storage.set_project_port(&id, port)
}

#[tauri::command]
pub fn touch_project(id: String, app: AppHandle, storage: State<'_, Storage>) -> AppResult<ProjectView> {
    let project = storage.touch_project(&id)?;
    tray::request_refresh(&app);
    Ok(project)
}

/// Removes the project from the list only; never deletes files on disk.
#[tauri::command]
pub async fn remove_project(
    id: String,
    app: AppHandle,
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<()> {
    // Never leave processes running for a project that disappears from the UI.
    let manager = manager.inner().clone();
    for kind in [ProcessKind::Preview, ProcessKind::Check, ProcessKind::Render] {
        manager.stop(&id, kind).await?;
    }
    storage.remove_project(&id)?;
    tray::request_refresh(&app);
    Ok(())
}

/// Opens the project folder in Finder / File Explorer.
#[tauri::command]
pub fn reveal_project(id: String, app: AppHandle, storage: State<'_, Storage>) -> AppResult<()> {
    let project = storage.project(&id)?;
    if !std::path::Path::new(&project.path).is_dir() {
        return Err(AppError::InvalidPath(format!(
            "the folder no longer exists: {}",
            project.path
        )));
    }
    app.opener()
        .open_path(&project.path, None::<&str>)
        .map_err(|err| AppError::Io(err.to_string()))
}

/// Classifies paths dropped on the window (projects, folders, media files).
#[tauri::command]
pub fn inspect_paths(paths: Vec<String>) -> Vec<DroppedItem> {
    paths.iter().map(|path| project_creator::classify(path)).collect()
}

/// The apps a project can be opened with, file manager first.
#[tauri::command]
pub async fn list_open_targets(
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
) -> AppResult<Vec<OpenTarget>> {
    let entries = env.effective_path(&storage.settings()).await;
    Ok(launcher::available(&entries))
}

/// Opens the project folder in a file manager, editor, terminal or Claude Code.
#[tauri::command]
pub async fn open_project_in(
    id: String,
    target: String,
    app: AppHandle,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
) -> AppResult<()> {
    if target == launcher::FILES_TARGET {
        return reveal_project(id, app, storage);
    }
    let project = storage.project(&id)?;
    let entries = env.effective_path(&storage.settings()).await;
    launcher::open(&target, Path::new(&project.path), &entries).await?;
    let _ = storage.touch_project(&id);
    tray::request_refresh(&app);
    Ok(())
}

// ---------------------------------------------------------------------------
// Managed processes
// ---------------------------------------------------------------------------

/// Resolves the settings, effective PATH and CLI invocation for a new run.
async fn prepare_cli(
    env: &EnvResolver,
    storage: &Storage,
) -> AppResult<(AppSettings, Vec<PathBuf>, CliResolution)> {
    let settings = storage.settings();
    let entries = env.effective_path(&settings).await;
    let cli = env_resolver::resolve_cli(&entries, &settings)?;
    Ok((settings, entries, cli))
}

#[tauri::command]
pub fn list_processes(manager: State<'_, ProcessManager>) -> Vec<ProcessSnapshot> {
    manager.snapshots()
}

/// Starts `hyperframes preview` for a project on its preferred port (default 3002;
/// the CLI moves to the next free port by itself when it is taken).
#[tauri::command]
pub async fn start_preview(
    project_id: String,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<ProcessSnapshot> {
    let manager = manager.inner().clone();
    launch_preview(&env, &storage, &manager, &project_id).await
}

/// Shared by the IPC command and the tray menu.
pub async fn launch_preview(
    env: &EnvResolver,
    storage: &Storage,
    manager: &ProcessManager,
    project_id: &str,
) -> AppResult<ProcessSnapshot> {
    let project = storage.project(project_id)?;
    let (settings, path_entries, cli) = prepare_cli(env, storage).await?;
    let port = project
        .preferred_port
        .unwrap_or(process_manager::DEFAULT_PREVIEW_PORT);
    let _ = storage.touch_project(project_id);
    manager
        .start(StartRequest {
            project,
            kind: ProcessKind::Preview,
            args: process_manager::preview_args(port),
            cli,
            path_entries,
            open_url_on_detect: settings.open_browser_on_preview,
            output_path: None,
        })
        .await
}

/// Stops a managed process (and its whole tree). Idempotent.
#[tauri::command]
pub async fn stop_process(
    project_id: String,
    kind: ProcessKind,
    manager: State<'_, ProcessManager>,
) -> AppResult<ProcessSnapshot> {
    let manager = manager.inner().clone();
    manager.stop(&project_id, kind).await
}

#[tauri::command]
pub async fn restart_preview(
    project_id: String,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<ProcessSnapshot> {
    manager
        .inner()
        .clone()
        .stop(&project_id, ProcessKind::Preview)
        .await?;
    start_preview(project_id, env, storage, manager).await
}

/// Opens a local preview URL in the default browser. Only loopback http(s) URLs
/// are accepted, so the frontend cannot be used to launch arbitrary targets.
#[tauri::command]
pub fn open_preview_url(url: String, app: AppHandle) -> AppResult<()> {
    if process_manager::detect_local_url(&url).as_deref() != Some(url.as_str()) {
        return Err(AppError::InvalidInput(format!("not a local preview URL: {url}")));
    }
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|err| AppError::Io(err.to_string()))
}

/// Runs `hyperframes check` (lint, runtime, layout, motion and contrast) on demand.
/// Pass / fail comes from the exit code.
#[tauri::command]
pub async fn start_check(
    project_id: String,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<ProcessSnapshot> {
    let project = storage.project(&project_id)?;
    let (_, path_entries, cli) = prepare_cli(&env, &storage).await?;
    let _ = storage.touch_project(&project_id);
    let manager = manager.inner().clone();
    manager
        .start(StartRequest {
            project,
            kind: ProcessKind::Check,
            args: vec!["check".into()],
            cli,
            path_entries,
            open_url_on_detect: false,
            output_path: None,
        })
        .await
}

/// Starts `hyperframes render` into `<project>/renders/`. Cancel with `stop_process`.
#[tauri::command]
pub async fn start_render(
    project_id: String,
    options: RenderOptions,
    env: State<'_, EnvResolver>,
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<ProcessSnapshot> {
    let project = storage.project(&project_id)?;
    let (_, path_entries, cli) = prepare_cli(&env, &storage).await?;
    let output = process_manager::default_render_output(&project.path, options.format.as_arg());
    if let Some(dir) = output.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let output = output.to_string_lossy().into_owned();
    let _ = storage.touch_project(&project_id);
    let manager = manager.inner().clone();
    manager
        .start(StartRequest {
            project,
            kind: ProcessKind::Render,
            args: process_manager::render_args(&options, &output),
            cli,
            path_entries,
            open_url_on_detect: false,
            output_path: Some(output),
        })
        .await
}

/// Reveals a finished render in Finder / File Explorer. Only paths produced by a
/// successful managed render are accepted.
#[tauri::command]
pub fn reveal_render_output(
    path: String,
    app: AppHandle,
    manager: State<'_, ProcessManager>,
) -> AppResult<()> {
    let known = manager.snapshots().iter().any(|snapshot| {
        snapshot
            .last_outcome
            .as_ref()
            .and_then(|outcome| outcome.output_path.as_deref())
            == Some(path.as_str())
    });
    if !known {
        return Err(AppError::InvalidInput(format!("not a known render output: {path}")));
    }
    let target = std::path::Path::new(&path);
    if target.exists() {
        app.opener()
            .reveal_item_in_dir(target)
            .map_err(|err| AppError::Io(err.to_string()))
    } else {
        // Some formats (png-sequence, hls) write a folder; fall back to the parent.
        let parent = target
            .parent()
            .ok_or_else(|| AppError::InvalidPath(format!("output not found: {path}")))?;
        app.opener()
            .open_path(parent.to_string_lossy(), None::<&str>)
            .map_err(|err| AppError::Io(err.to_string()))
    }
}

// ---------------------------------------------------------------------------
// Orphan processes
// ---------------------------------------------------------------------------

/// Lists `hyperframes` process trees that are not managed by this app.
#[tauri::command]
pub async fn scan_orphans(
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<Vec<OrphanProcess>> {
    let projects: Vec<_> = storage.list_projects().into_iter().map(|v| v.project).collect();
    let managed = manager.managed_pids();
    tokio::task::spawn_blocking(move || orphan_scanner::scan(&projects, &managed))
        .await
        .map_err(|err| AppError::Process(format!("scan failed: {err}")))
}

/// Kills the given orphan trees (each re-validated against a fresh scan).
#[tauri::command]
pub async fn kill_orphans(
    targets: Vec<OrphanTarget>,
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<OrphanKillReport> {
    let projects: Vec<_> = storage.list_projects().into_iter().map(|v| v.project).collect();
    let managed = manager.managed_pids();
    Ok(orphan_scanner::kill(targets, projects, managed).await)
}

/// Kills every orphan tree found by a fresh scan.
#[tauri::command]
pub async fn kill_all_orphans(
    storage: State<'_, Storage>,
    manager: State<'_, ProcessManager>,
) -> AppResult<OrphanKillReport> {
    let projects: Vec<_> = storage.list_projects().into_iter().map(|v| v.project).collect();
    let managed = manager.managed_pids();
    let scan_projects = projects.clone();
    let scan_managed = managed.clone();
    let current = tokio::task::spawn_blocking(move || orphan_scanner::scan(&scan_projects, &scan_managed))
        .await
        .map_err(|err| AppError::Process(format!("scan failed: {err}")))?;
    let targets = current
        .iter()
        .map(|o| OrphanTarget { pid: o.pid, start_time: o.start_time })
        .collect();
    Ok(orphan_scanner::kill(targets, projects, managed).await)
}
