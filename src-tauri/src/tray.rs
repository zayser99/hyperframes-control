//! System tray / menu bar icon.
//!
//! The icon reflects whether any preview is running; the menu offers a status
//! header, a Start / Stop toggle for the active project, "Open Preview URL",
//! "Show Window" and "Quit & Stop All".
//!
//! Refreshes are requested from anywhere (including from inside the process
//! manager's locked sections) through a `Notify`; a background task debounces
//! them, recomputes the view and only touches the native menu when something
//! visible changed — render progress events do not rebuild the menu.

use crate::commands;
use crate::env_resolver::EnvResolver;
use crate::models::{AppError, AppResult, ProcessKind, ProcessStatus, Project};
use crate::process_manager::ProcessManager;
use crate::storage::Storage;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Notify;

const TRAY_ID: &str = "main-tray";
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(80);

/// Frontend event used to surface errors from tray actions as toasts.
pub const EVENT_APP_ERROR: &str = "app-error";

mod menu_id {
    pub const STATUS: &str = "status";
    pub const TOGGLE_PREVIEW: &str = "toggle-preview";
    pub const OPEN_URL: &str = "open-url";
    pub const SHOW_WINDOW: &str = "show-window";
    pub const QUIT: &str = "quit";
}

/// Everything visible in the tray; compared to skip redundant native updates.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayView {
    running: bool,
    header: String,
    toggle_label: String,
    toggle_enabled: bool,
    url: Option<String>,
    tooltip: String,
}

/// Tauri-managed tray state.
pub struct TrayState {
    refresh: Arc<Notify>,
    last_view: Mutex<Option<TrayView>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppErrorPayload {
    title: String,
    message: String,
}

// ---------------------------------------------------------------------------
// Setup
// ---------------------------------------------------------------------------

/// Creates the tray icon and starts the debounced refresh task.
pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let view = compute_view(app);
    let menu = build_menu(app, &view)?;

    let builder = TrayIconBuilder::with_id(TRAY_ID);
    // macOS: template icons adapt to light / dark menu bars.
    let builder = if cfg!(target_os = "macos") {
        builder.icon_templated(icon_for(view.running)?)
    } else {
        builder.icon(icon_for(view.running)?)
    };
    builder
        .tooltip(&view.tooltip)
        .menu(&menu)
        // macOS convention: the menu opens on left click. Elsewhere left click
        // shows the window and right click opens the menu.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| handle_menu_event(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if cfg!(target_os = "macos") {
                return;
            }
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    let refresh = Arc::new(Notify::new());
    app.manage(TrayState {
        refresh: refresh.clone(),
        last_view: Mutex::new(Some(view)),
    });

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            refresh.notified().await;
            // Coalesce bursts (e.g. render progress) into one refresh.
            tokio::time::sleep(REFRESH_DEBOUNCE).await;
            if let Err(err) = apply_refresh(&handle) {
                eprintln!("[tray] refresh failed: {err}");
            }
        }
    });
    Ok(())
}

/// Asks the tray to re-render soon. Safe to call from any thread or lock.
pub fn request_refresh(app: &AppHandle) {
    if let Some(state) = app.try_state::<TrayState>() {
        state.refresh.notify_one();
    }
}

fn apply_refresh(app: &AppHandle) -> tauri::Result<()> {
    let Some(state) = app.try_state::<TrayState>() else {
        return Ok(());
    };
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return Ok(());
    };
    let view = compute_view(app);
    let previous = {
        let mut last = state.last_view.lock().unwrap_or_else(|p| p.into_inner());
        if last.as_ref() == Some(&view) {
            return Ok(());
        }
        last.replace(view.clone())
    };
    update_tray(app, &tray, &view, previous.as_ref())
}

fn update_tray(
    app: &AppHandle,
    tray: &TrayIcon,
    view: &TrayView,
    previous: Option<&TrayView>,
) -> tauri::Result<()> {
    if previous.is_none_or(|p| p.running != view.running) {
        if cfg!(target_os = "macos") {
            tray.set_icon_templated(Some(icon_for(view.running)?))?;
        } else {
            tray.set_icon(Some(icon_for(view.running)?))?;
        }
    }
    tray.set_tooltip(Some(&view.tooltip))?;
    tray.set_menu(Some(build_menu(app, view)?))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------

/// The project the tray toggle acts on: the active one, else the first.
fn active_project(app: &AppHandle) -> Option<Project> {
    let storage = app.try_state::<Storage>()?;
    let projects: Vec<Project> = storage.list_projects().into_iter().map(|v| v.project).collect();
    let active_id = storage.settings().active_project_id;
    active_id
        .and_then(|id| projects.iter().find(|p| p.id == id).cloned())
        .or_else(|| projects.into_iter().next())
}

fn compute_view(app: &AppHandle) -> TrayView {
    let project = active_project(app);
    let manager = app.try_state::<ProcessManager>();
    let storage = app.try_state::<Storage>();
    let snapshots = manager.as_ref().map(|m| m.snapshots()).unwrap_or_default();
    let project_name = |id: &str| -> String {
        storage
            .as_ref()
            .and_then(|s| s.project(id).ok())
            .map(|p| p.name)
            .unwrap_or_else(|| "unknown project".into())
    };

    let previews: Vec<_> = snapshots
        .iter()
        .filter(|s| s.kind == ProcessKind::Preview && s.status.is_busy())
        .collect();
    let running = previews.iter().any(|s| s.status == ProcessStatus::Running);

    let header = match previews.as_slice() {
        [] => "Preview: Stopped".to_string(),
        [only] => {
            let state = match only.status {
                ProcessStatus::Running => "Running",
                ProcessStatus::Stopping => "Stopping",
                _ => "Starting",
            };
            format!("Preview: {state} ({})", project_name(&only.project_id))
        }
        many => format!("Previews: {} running", many.len()),
    };

    let active_snapshot = project
        .as_ref()
        .and_then(|p| snapshots.iter().find(|s| s.project_id == p.id && s.kind == ProcessKind::Preview));
    let active_status = active_snapshot.map(|s| s.status).unwrap_or(ProcessStatus::Idle);
    let (toggle_label, toggle_enabled) = match (&project, active_status) {
        (None, _) => ("Start Preview (no project)".to_string(), false),
        (Some(_), ProcessStatus::Stopping) => ("Stopping Preview…".to_string(), false),
        (Some(p), status) if status.is_busy() => (format!("Stop Preview — {}", p.name), true),
        (Some(p), _) => (format!("Start Preview — {}", p.name), true),
    };

    // Prefer the active project's URL, else any running preview's.
    let url = active_snapshot
        .and_then(|s| s.url.clone())
        .or_else(|| previews.iter().find_map(|s| s.url.clone()));

    let tooltip = format!("HyperFrames Control — {header}");
    TrayView {
        running,
        header,
        toggle_label,
        toggle_enabled,
        url,
        tooltip,
    }
}

fn build_menu(app: &AppHandle, view: &TrayView) -> tauri::Result<Menu<tauri::Wry>> {
    let status = MenuItem::with_id(app, menu_id::STATUS, &view.header, false, None::<&str>)?;
    let toggle = MenuItem::with_id(
        app,
        menu_id::TOGGLE_PREVIEW,
        &view.toggle_label,
        view.toggle_enabled,
        None::<&str>,
    )?;
    let open_url = MenuItem::with_id(
        app,
        menu_id::OPEN_URL,
        "Open Preview URL",
        view.url.is_some(),
        None::<&str>,
    )?;
    let show = MenuItem::with_id(app, menu_id::SHOW_WINDOW, "Show Window", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, menu_id::QUIT, "Quit & Stop All", true, None::<&str>)?;
    Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &toggle,
            &open_url,
            &PredefinedMenuItem::separator(app)?,
            &show,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )
}

fn icon_for(running: bool) -> tauri::Result<Image<'static>> {
    let bytes: &'static [u8] = match (cfg!(target_os = "macos"), running) {
        (true, false) => include_bytes!("../icons/tray/mac-idle.png"),
        (true, true) => include_bytes!("../icons/tray/mac-running.png"),
        (false, false) => include_bytes!("../icons/tray/light-idle.png"),
        (false, true) => include_bytes!("../icons/tray/light-running.png"),
    };
    Image::from_bytes(bytes)
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        menu_id::TOGGLE_PREVIEW => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) = toggle_active_preview(&app).await {
                    report_error(&app, "Could not toggle preview", &err.to_string());
                }
            });
        }
        menu_id::OPEN_URL => {
            if let Some(url) = compute_view(app).url {
                if let Err(err) = app.opener().open_url(&url, None::<&str>) {
                    report_error(app, "Could not open the browser", &err.to_string());
                }
            }
        }
        menu_id::SHOW_WINDOW => show_main_window(app),
        // Goes through RunEvent::ExitRequested, which stops every process tree first.
        menu_id::QUIT => app.exit(0),
        _ => {}
    }
}

/// Starts or stops the active project's preview.
pub async fn toggle_active_preview(app: &AppHandle) -> AppResult<()> {
    let project = active_project(app)
        .ok_or_else(|| AppError::InvalidState("no project to preview: add one first".into()))?;
    let manager = app
        .try_state::<ProcessManager>()
        .ok_or_else(|| AppError::InvalidState("process manager not ready".into()))?
        .inner()
        .clone();
    if manager.snapshot(&project.id, ProcessKind::Preview).status.is_busy() {
        manager.stop(&project.id, ProcessKind::Preview).await?;
    } else {
        let env = app
            .try_state::<EnvResolver>()
            .ok_or_else(|| AppError::InvalidState("environment not ready".into()))?;
        let storage = app
            .try_state::<Storage>()
            .ok_or_else(|| AppError::InvalidState("storage not ready".into()))?;
        commands::launch_preview(&env, &storage, &manager, &project.id).await?;
    }
    Ok(())
}

/// Shows, un-minimizes and focuses the main window.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Shows the window and surfaces an error as a toast in the frontend.
fn report_error(app: &AppHandle, title: &str, message: &str) {
    eprintln!("[tray] {title}: {message}");
    show_main_window(app);
    let _ = app.emit(
        EVENT_APP_ERROR,
        AppErrorPayload {
            title: title.to_string(),
            message: message.to_string(),
        },
    );
}
