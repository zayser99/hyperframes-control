//! HyperFrames Control: Tauri application setup.
//!
//! Wires plugins, managed state, the IPC command surface and the exit hooks that
//! guarantee no managed `hyperframes` process outlives the app. Domain logic lives
//! in the sibling modules.

mod cli_job;
mod commands;
mod doctor;
mod env_resolver;
mod launcher;
mod models;
mod orphan_scanner;
mod process_manager;
mod process_tree;
mod project_creator;
mod storage;
mod tray;

use env_resolver::EnvResolver;
use process_manager::{ProcessManager, TauriProcessEvents};
use std::sync::Arc;
use storage::Storage;
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(EnvResolver::new())
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let storage = Storage::load(&config_dir)?;
            app.manage(storage);
            app.manage(ProcessManager::new(Arc::new(TauriProcessEvents::new(
                app.handle().clone(),
            ))));

            tray::init(app.handle())?;

            #[cfg(unix)]
            spawn_signal_listener(app.handle().clone());

            #[cfg(debug_assertions)]
            dev_autostart_preview(app.handle().clone());

            // Warm the PATH cache in the background: the login-shell query can take
            // a second or two when nvm & co. are initialized in the shell rc files.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                handle.state::<EnvResolver>().user_path().await;
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Close-to-tray: hide instead of closing; processes keep running and
            // the tray offers "Show Window" and "Quit & Stop All".
            if let WindowEvent::CloseRequested { api, .. } = event {
                let close_to_tray = window
                    .app_handle()
                    .try_state::<Storage>()
                    .is_some_and(|storage| storage.settings().close_to_tray);
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_environment_info,
            commands::test_cli,
            commands::get_settings,
            commands::update_settings,
            commands::set_active_project,
            commands::list_projects,
            commands::add_project,
            commands::create_project,
            commands::rename_project,
            commands::set_project_port,
            commands::touch_project,
            commands::remove_project,
            commands::reveal_project,
            commands::inspect_paths,
            commands::list_open_targets,
            commands::open_project_in,
            commands::run_doctor,
            commands::ensure_browser,
            commands::list_processes,
            commands::start_preview,
            commands::stop_process,
            commands::restart_preview,
            commands::open_preview_url,
            commands::start_check,
            commands::start_render,
            commands::reveal_render_output,
            commands::scan_orphans,
            commands::kill_orphans,
            commands::kill_all_orphans,
        ])
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(err) => {
            eprintln!("error while building HyperFrames Control: {err}");
            std::process::exit(1);
        }
    };

    app.run(handle_run_event);
}

/// SIGTERM / SIGINT / SIGHUP (Ctrl+C in a terminal, logout, `kill`) bypass Tauri's
/// exit events, which would orphan the process groups. Route the first signal
/// through the graceful exit path; a second one hard-kills everything at once.
#[cfg(unix)]
fn spawn_signal_listener(app: AppHandle) {
    use tokio::signal::unix::{SignalKind, signal};
    tauri::async_runtime::spawn(async move {
        let (Ok(mut term), Ok(mut int), Ok(mut hup)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
            signal(SignalKind::hangup()),
        ) else {
            eprintln!("[signals] could not install signal handlers");
            return;
        };
        let mut received = 0u32;
        loop {
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
                _ = hup.recv() => {}
            }
            received += 1;
            if received == 1 {
                eprintln!("[signals] shutting down: stopping managed processes…");
                app.exit(0);
            } else {
                if let Some(manager) = app.try_state::<ProcessManager>() {
                    manager.kill_all_now();
                }
                std::process::exit(130);
            }
        }
    });
}

/// Development aid (debug builds only): `HFC_DEV_AUTOSTART_PREVIEW=1` starts the
/// active project's preview at launch, to exercise the tray and the exit cleanup
/// without clicking through the UI.
#[cfg(debug_assertions)]
fn dev_autostart_preview(app: AppHandle) {
    if std::env::var("HFC_DEV_AUTOSTART_PREVIEW").as_deref() != Ok("1") {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        match tray::toggle_active_preview(&app).await {
            Ok(()) => eprintln!("[dev] autostarted the active project's preview"),
            Err(err) => eprintln!("[dev] autostart failed: {err}"),
        }
    });
}

/// Exit hooks: stop every managed process tree before the app goes away.
fn handle_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { api, code, .. } => {
            let Some(manager) = app.try_state::<ProcessManager>() else {
                return;
            };
            if manager.is_shutdown_complete() || !manager.has_active() {
                return;
            }
            // Keep the app alive while process trees shut down gracefully, then
            // exit for real (the next ExitRequested passes straight through).
            api.prevent_exit();
            if manager.begin_shutdown() {
                let manager = manager.inner().clone();
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    manager.stop_all().await;
                    manager.mark_shutdown_complete();
                    app.exit(code.unwrap_or(0));
                });
            }
        }
        // macOS: clicking the Dock icon brings a hidden window back.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => tray::show_main_window(app),
        RunEvent::Exit => {
            // Last resort (e.g. exit forced while the graceful stop was running).
            if let Some(manager) = app.try_state::<ProcessManager>() {
                manager.kill_all_now();
            }
        }
        _ => {}
    }
}
