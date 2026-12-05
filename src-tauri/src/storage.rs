//! Persistent configuration: settings and the project list.
//!
//! Data lives in `<app_config_dir>/config.json` and is written atomically
//! (write to a temp file, fsync, rename) so a crash never leaves a truncated file.
//! A corrupt file is moved aside (`config.json.corrupt-<timestamp>`) and the app
//! starts with defaults instead of failing.

use crate::models::{
    AppError, AppResult, AppSettings, PersistedConfig, Project, ProjectView, now_millis,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const CONFIG_FILE_NAME: &str = "config.json";
const MAX_PROJECT_NAME_LEN: usize = 120;

/// Tauri-managed storage state.
pub struct Storage {
    file_path: PathBuf,
    data: Mutex<PersistedConfig>,
}

impl Storage {
    /// Loads (or initializes) the config file inside `config_dir`.
    pub fn load(config_dir: &Path) -> AppResult<Self> {
        fs::create_dir_all(config_dir)?;
        let file_path = config_dir.join(CONFIG_FILE_NAME);
        let data = match fs::read_to_string(&file_path) {
            Ok(text) => match serde_json::from_str::<PersistedConfig>(&text) {
                Ok(config) => config,
                Err(err) => {
                    let backup = config_dir.join(format!(
                        "{CONFIG_FILE_NAME}.corrupt-{}",
                        now_millis()
                    ));
                    eprintln!(
                        "[storage] config is corrupt ({err}); moving it to {}",
                        backup.display()
                    );
                    fs::rename(&file_path, &backup)?;
                    PersistedConfig::default()
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => PersistedConfig::default(),
            Err(err) => return Err(err.into()),
        };
        Ok(Self {
            file_path,
            data: Mutex::new(data),
        })
    }

    /// Locks the in-memory config, recovering from a poisoned lock (the data is
    /// plain values, so a panic mid-update cannot leave it structurally invalid).
    fn lock(&self) -> MutexGuard<'_, PersistedConfig> {
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Applies `mutate` to a copy of the config, persists it, then commits it in memory.
    /// If persisting fails the in-memory state is left untouched.
    fn update<T>(&self, mutate: impl FnOnce(&mut PersistedConfig) -> AppResult<T>) -> AppResult<T> {
        let mut guard = self.lock();
        let mut next = guard.clone();
        let value = mutate(&mut next)?;
        write_atomic(&self.file_path, &next)?;
        *guard = next;
        Ok(value)
    }

    // -- Settings ----------------------------------------------------------

    pub fn settings(&self) -> AppSettings {
        self.lock().settings.clone()
    }

    pub fn update_settings(&self, settings: AppSettings) -> AppResult<AppSettings> {
        let settings = normalize_settings(settings)?;
        self.update(|config| {
            config.settings = settings.clone();
            Ok(settings)
        })
    }

    pub fn set_active_project(&self, id: Option<String>) -> AppResult<()> {
        self.update(|config| {
            if let Some(id) = &id {
                find_index(config, id)?;
            }
            config.settings.active_project_id = id;
            Ok(())
        })
    }

    // -- Projects ----------------------------------------------------------

    pub fn project(&self, id: &str) -> AppResult<Project> {
        let config = self.lock();
        let index = find_index(&config, id)?;
        Ok(config.projects[index].clone())
    }

    pub fn list_projects(&self) -> Vec<ProjectView> {
        self.lock().projects.iter().cloned().map(to_view).collect()
    }

    /// Registers a directory. Adding an already-registered path returns the existing entry.
    pub fn add_project(&self, raw_path: &str) -> AppResult<ProjectView> {
        let path = canonical_dir(raw_path)?;
        let path_string = path.to_string_lossy().into_owned();
        let default_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path_string.clone());

        self.update(|config| {
            if let Some(existing) = config.projects.iter().find(|p| p.path == path_string) {
                return Ok(to_view(existing.clone()));
            }
            let now = now_millis();
            let project = Project {
                id: uuid::Uuid::new_v4().to_string(),
                name: default_name,
                path: path_string,
                preferred_port: None,
                last_used_at: Some(now),
                created_at: now,
            };
            config.projects.push(project.clone());
            Ok(to_view(project))
        })
    }

    pub fn rename_project(&self, id: &str, name: &str) -> AppResult<ProjectView> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::InvalidInput("project name cannot be empty".into()));
        }
        if name.chars().count() > MAX_PROJECT_NAME_LEN {
            return Err(AppError::InvalidInput(format!(
                "project name is longer than {MAX_PROJECT_NAME_LEN} characters"
            )));
        }
        self.update(|config| {
            let index = find_index(config, id)?;
            config.projects[index].name = name.to_string();
            Ok(to_view(config.projects[index].clone()))
        })
    }

    pub fn set_project_port(&self, id: &str, port: Option<u16>) -> AppResult<ProjectView> {
        if port.is_some_and(|p| p < 1024) {
            return Err(AppError::InvalidInput(
                "the preferred port must be between 1024 and 65535".into(),
            ));
        }
        self.update(|config| {
            let index = find_index(config, id)?;
            config.projects[index].preferred_port = port;
            Ok(to_view(config.projects[index].clone()))
        })
    }

    /// Updates `lastUsedAt` and marks the project as active.
    pub fn touch_project(&self, id: &str) -> AppResult<ProjectView> {
        self.update(|config| {
            let index = find_index(config, id)?;
            config.projects[index].last_used_at = Some(now_millis());
            config.settings.active_project_id = Some(id.to_string());
            Ok(to_view(config.projects[index].clone()))
        })
    }

    /// Removes a project from the list. Files on disk are never touched.
    pub fn remove_project(&self, id: &str) -> AppResult<()> {
        self.update(|config| {
            let index = find_index(config, id)?;
            config.projects.remove(index);
            if config.settings.active_project_id.as_deref() == Some(id) {
                config.settings.active_project_id = None;
            }
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn find_index(config: &PersistedConfig, id: &str) -> AppResult<usize> {
    config
        .projects
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| AppError::ProjectNotFound(id.to_string()))
}

fn to_view(project: Project) -> ProjectView {
    let dir = Path::new(&project.path);
    let exists = dir.is_dir();
    let looks_like_project =
        exists && (dir.join("index.html").is_file() || dir.join("hyperframes.json").is_file());
    ProjectView {
        project,
        exists,
        looks_like_project,
    }
}

fn canonical_dir(raw_path: &str) -> AppResult<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidPath("the path is empty".into()));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(AppError::InvalidPath(format!("not an absolute path: {trimmed}")));
    }
    let canonical = dunce_canonicalize(&path)
        .map_err(|err| AppError::InvalidPath(format!("{trimmed}: {err}")))?;
    if !canonical.is_dir() {
        return Err(AppError::InvalidPath(format!("not a directory: {trimmed}")));
    }
    Ok(canonical)
}

/// `fs::canonicalize` without the `\\?\` verbatim prefix on Windows, which many
/// tools (including Node) handle poorly as a working directory.
fn dunce_canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    let canonical = fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        let text = canonical.to_string_lossy();
        if let Some(stripped) = text.strip_prefix(r"\\?\") {
            if !stripped.starts_with("UNC\\") {
                return Ok(PathBuf::from(stripped));
            }
        }
    }
    Ok(canonical)
}

fn normalize_settings(mut settings: AppSettings) -> AppResult<AppSettings> {
    let clean = |value: Option<String>| value.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    settings.cli_path_override = clean(settings.cli_path_override);
    settings.node_bin_dir_override = clean(settings.node_bin_dir_override);
    settings.active_project_id = clean(settings.active_project_id);

    if let Some(cli) = &settings.cli_path_override {
        if !Path::new(cli).is_absolute() {
            return Err(AppError::InvalidPath(format!(
                "the CLI path must be absolute: {cli}"
            )));
        }
    }
    if let Some(dir) = &settings.node_bin_dir_override {
        let path = Path::new(dir);
        if !path.is_absolute() || !path.is_dir() {
            return Err(AppError::InvalidPath(format!(
                "the Node bin directory must be an existing absolute directory: {dir}"
            )));
        }
    }
    Ok(settings)
}

/// Serializes `config` and atomically replaces `target`.
fn write_atomic(target: &Path, config: &PersistedConfig) -> AppResult<()> {
    let json = serde_json::to_vec_pretty(config)?;
    let dir = target
        .parent()
        .ok_or_else(|| AppError::InvalidPath(format!("no parent dir for {}", target.display())))?;
    let tmp = dir.join(format!(".{CONFIG_FILE_NAME}.{}.tmp", uuid::Uuid::new_v4()));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&json)?;
        file.sync_all()?;
        drop(file);
        // `rename` replaces the destination atomically on Unix and (since Rust 1.5x,
        // via MoveFileEx/FileRenameInfoEx) on Windows as well.
        fs::rename(&tmp, target)
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hf-control-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn project_lifecycle_persists() {
        let config_dir = temp_dir();
        let project_dir = temp_dir();
        fs::write(project_dir.join("index.html"), "<html></html>").expect("write index");

        let storage = Storage::load(&config_dir).expect("load");
        let added = storage
            .add_project(&project_dir.to_string_lossy())
            .expect("add");
        assert!(added.exists && added.looks_like_project);

        // Adding the same path again is idempotent.
        let again = storage
            .add_project(&project_dir.to_string_lossy())
            .expect("add again");
        assert_eq!(again.project.id, added.project.id);

        storage
            .rename_project(&added.project.id, "Renamed")
            .expect("rename");
        storage
            .set_project_port(&added.project.id, Some(4567))
            .expect("port");

        let reloaded = Storage::load(&config_dir).expect("reload");
        let projects = reloaded.list_projects();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].project.name, "Renamed");
        assert_eq!(projects[0].project.preferred_port, Some(4567));

        reloaded.remove_project(&added.project.id).expect("remove");
        assert!(reloaded.list_projects().is_empty());
        assert!(project_dir.is_dir(), "removing must not delete files");

        let _ = fs::remove_dir_all(config_dir);
        let _ = fs::remove_dir_all(project_dir);
    }

    #[test]
    fn corrupt_config_is_moved_aside() {
        let config_dir = temp_dir();
        fs::write(config_dir.join(CONFIG_FILE_NAME), "{ not json").expect("write");
        let storage = Storage::load(&config_dir).expect("load");
        assert!(storage.list_projects().is_empty());
        let backups = fs::read_dir(&config_dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        assert_eq!(backups, 1);
        let _ = fs::remove_dir_all(config_dir);
    }

    #[test]
    fn rejects_relative_and_missing_paths() {
        let config_dir = temp_dir();
        let storage = Storage::load(&config_dir).expect("load");
        assert!(matches!(
            storage.add_project("relative/path"),
            Err(AppError::InvalidPath(_))
        ));
        assert!(matches!(
            storage.add_project("/definitely/not/here/hf"),
            Err(AppError::InvalidPath(_))
        ));
        let _ = fs::remove_dir_all(config_dir);
    }
}
