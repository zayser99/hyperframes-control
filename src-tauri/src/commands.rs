//! IPC command surface exposed to the frontend.
//!
//! Commands stay thin: they pull managed state, delegate to the domain modules and
//! return typed `AppResult` values that serialize as `{ kind, message }` on error.

use crate::env_resolver::{self, EnvResolver};
use crate::models::{
    AppError, AppResult, AppSettings, CliResolution, CliTestResult, EnvironmentInfo,
    ProcessKind, ProcessSnapshot, ProjectView,
};
use crate::process_manager::{self, ProcessManager, StartRequest};
use crate::storage::Storage;
use std::path::PathBuf;
use tauri::{AppHandle, State};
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
pub fn set_active_project(id: Option<String>, storage: State<'_, Storage>) -> AppResult<()> {
    storage.set_active_project(id)
}

// ---------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_projects(storage: State<'_, Storage>) -> Vec<ProjectView> {
    storage.list_projects()
}

#[tauri::command]
pub fn add_project(path: String, storage: State<'_, Storage>) -> AppResult<ProjectView> {
    storage.add_project(&path)
}

#[tauri::command]
pub fn rename_project(
    id: String,
    name: String,
    storage: State<'_, Storage>,
) -> AppResult<ProjectView> {
    storage.rename_project(&id, &name)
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
pub fn touch_project(id: String, storage: State<'_, Storage>) -> AppResult<ProjectView> {
    storage.touch_project(&id)
}

/// Removes the project from the list only; never deletes files on disk.
#[tauri::command]
pub fn remove_project(id: String, storage: State<'_, Storage>) -> AppResult<()> {
    storage.remove_project(&id)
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
    let project = storage.project(&project_id)?;
    let (settings, path_entries, cli) = prepare_cli(&env, &storage).await?;
    let port = project
        .preferred_port
        .unwrap_or(process_manager::DEFAULT_PREVIEW_PORT);
    let _ = storage.touch_project(&project_id);
    let manager = manager.inner().clone();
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
