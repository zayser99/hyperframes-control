//! Creates new HyperFrames projects with `hyperframes init`.
//!
//! `init <name>` scaffolds `<cwd>/<name>` (index.html, hyperframes.json, meta.json,
//! package.json, AGENTS.md, CLAUDE.md; examples add compositions/ and assets/). The
//! request is validated up front so the CLI never sees a dangerous argument, the
//! run is time-limited and killed as a whole tree, and whatever the run wrote is
//! removed again when it fails (a failed `--example` download leaves a folder
//! behind).
//!
//! `--video` / `--audio` start the project from a media file. By default the CLI
//! then transcribes it with whisper, which downloads about 1 GB on first use;
//! that is opt-in here (`transcribe`) and gets a much longer time limit.

use crate::cli_job::{self, LineSink, OneShot};
use crate::models::{
    AppError, AppResult, CliLaunchKind, CliResolution, CreateProjectRequest, DroppedItem, DroppedKind,
};
use std::path::{Path, PathBuf};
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

/// `--video` formats (see `init --help`).
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "webm", "mov"];
/// `--audio` formats.
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "wav", "m4a"];
/// Files the OS drops into folders by itself; a folder holding only these is empty.
const JUNK_FILES: &[&str] = &[".DS_Store", "Thumbs.db", "desktop.ini"];

const MAX_NAME_LEN: usize = 100;
/// Examples are downloaded from the HyperFrames registry; npx may also have to
/// download the CLI itself on first use.
const TIMEOUT_DIRECT: Duration = Duration::from_secs(120);
const TIMEOUT_NPX: Duration = Duration::from_secs(300);
/// Transcription downloads whisper and a model (~1 GB) the first time.
const TIMEOUT_TRANSCRIBE: Duration = Duration::from_secs(30 * 60);

/// Kind of media file accepted by `init`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
}

/// Classifies a file by extension.
pub fn media_kind(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Audio)
    } else {
        None
    }
}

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
    /// Otherwise it was empty, and only its contents are removed.
    target_is_new: bool,
    /// OS junk files to delete first: the CLI refuses a folder holding them.
    junk: Vec<PathBuf>,
    /// The run transcribes a media file (whisper; slow the first time).
    transcribes: bool,
}

impl PreparedInit {
    /// How long the CLI may take.
    pub fn timeout(&self, kind: CliLaunchKind) -> Duration {
        if self.transcribes {
            return TIMEOUT_TRANSCRIBE;
        }
        match kind {
            CliLaunchKind::Npx => TIMEOUT_NPX,
            CliLaunchKind::Direct => TIMEOUT_DIRECT,
        }
    }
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
    let (target_is_new, junk) = match std::fs::symlink_metadata(&target) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (true, Vec::new()),
        Err(err) => return Err(AppError::Io(format!("{}: {err}", target.display()))),
        Ok(meta) if !meta.is_dir() => {
            return Err(AppError::InvalidInput(format!(
                "a file named \"{name}\" already exists in that folder"
            )));
        }
        Ok(_) => match empty_folder_junk(&target)? {
            Some(junk) => (false, junk),
            None => {
                return Err(AppError::InvalidInput(format!(
                    "the folder \"{name}\" already exists and is not empty"
                )));
            }
        },
    };

    let mut args = vec!["init".to_string(), name, "--non-interactive".to_string()];

    // None = the CLI's default: a video's own shape, else the template's.
    if let Some(resolution) = request.resolution.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        if !RESOLUTIONS.contains(&resolution) {
            return Err(AppError::InvalidInput(format!("unknown resolution \"{resolution}\"")));
        }
        args.push("--resolution".to_string());
        args.push(resolution.to_string());
    }

    let example = request
        .example
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty() && *e != "blank");
    let media = request.media.as_deref().map(str::trim).filter(|m| !m.is_empty());
    let mut transcribes = false;

    if let Some(media) = media {
        if example.is_some() {
            return Err(AppError::InvalidInput(
                "start from either an example or a media file, not both".into(),
            ));
        }
        let (flag, path) = validate_media(media)?;
        args.push(flag.to_string());
        args.push(path.to_string_lossy().into_owned());
        if request.transcribe {
            transcribes = true;
            if let Some(language) = request.language.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
                if !is_valid_language(language) {
                    return Err(AppError::InvalidInput(format!("invalid language code \"{language}\"")));
                }
                args.push("--language".to_string());
                args.push(language.to_string());
            }
        } else {
            args.push("--skip-transcribe".to_string());
        }
    } else if let Some(example) = example {
        if !is_valid_example(example) {
            return Err(AppError::InvalidInput(format!("invalid example name \"{example}\"")));
        }
        args.push("--example".to_string());
        args.push(example.to_string());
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
        junk,
        transcribes,
    })
}

/// Runs `hyperframes init`, forwarding its output lines to `on_line`. On failure
/// the error carries the CLI's own reason and whatever the run wrote is removed.
pub async fn run(
    prepared: &PreparedInit,
    cli: &CliResolution,
    path_entries: &[PathBuf],
    on_line: Option<LineSink>,
) -> AppResult<()> {
    for junk in &prepared.junk {
        std::fs::remove_file(junk).map_err(|err| AppError::Io(format!("{}: {err}", junk.display())))?;
    }
    let result = cli_job::run(
        OneShot {
            cli,
            args: &prepared.args,
            cwd: Some(&prepared.parent),
            path_entries,
            timeout: prepared.timeout(cli.kind),
            label: "hyperframes init",
        },
        on_line,
    )
    .await
    .and_then(|output| output.into_result("hyperframes init"))
    .and_then(|_| {
        if prepared.target.join("index.html").is_file() {
            Ok(())
        } else {
            Err(AppError::Process(format!(
                "hyperframes init finished but {} has no index.html",
                prepared.target.display()
            )))
        }
    });
    if result.is_err() {
        clean_up(prepared);
    }
    result
}

/// Undoes a failed run: removes the folder it created, or empties the folder that
/// was empty before it started.
fn clean_up(prepared: &PreparedInit) {
    let target = &prepared.target;
    if !target.exists() {
        return;
    }
    if prepared.target_is_new {
        if let Err(err) = std::fs::remove_dir_all(target) {
            eprintln!("[init] could not remove {}: {err}", target.display());
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(target) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let removed = match entry.file_type() {
            Ok(kind) if kind.is_dir() => std::fs::remove_dir_all(&path),
            _ => std::fs::remove_file(&path),
        };
        if let Err(err) = removed {
            eprintln!("[init] could not remove {}: {err}", path.display());
        }
    }
}

/// `Some(junk files)` when the folder is empty apart from OS junk files.
fn empty_folder_junk(dir: &Path) -> AppResult<Option<Vec<PathBuf>>> {
    let mut junk = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|err| AppError::Io(format!("{}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| AppError::Io(format!("{}: {err}", dir.display())))?;
        let is_junk = entry.file_name().to_str().is_some_and(|n| JUNK_FILES.contains(&n))
            && entry.file_type().is_ok_and(|t| t.is_file());
        if !is_junk {
            return Ok(None);
        }
        junk.push(entry.path());
    }
    Ok(Some(junk))
}

/// Says what a path dropped on the window is, for the drag & drop flow.
pub fn classify(raw: &str) -> DroppedItem {
    let path = Path::new(raw);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| raw.to_string());
    let parent = path.parent().map(|p| p.to_string_lossy().into_owned());
    let kind = if path.is_dir() {
        if path.join("index.html").is_file() || path.join("hyperframes.json").is_file() {
            DroppedKind::Project
        } else if matches!(empty_folder_junk(path), Ok(Some(_))) {
            DroppedKind::EmptyFolder
        } else {
            DroppedKind::Folder
        }
    } else if path.is_file() {
        match media_kind(path) {
            Some(MediaKind::Video) => DroppedKind::Video,
            Some(MediaKind::Audio) => DroppedKind::Audio,
            None => DroppedKind::Other,
        }
    } else {
        DroppedKind::Other
    };
    DroppedItem {
        path: raw.to_string(),
        name,
        parent,
        kind,
    }
}

/// An absolute path to an existing video or audio file in a supported format.
fn validate_media(raw: &str) -> AppResult<(&'static str, PathBuf)> {
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(AppError::InvalidPath(format!("{raw} is not an absolute path")));
    }
    if !path.is_file() {
        return Err(AppError::InvalidPath(format!("{raw} is not an existing file")));
    }
    match media_kind(path) {
        Some(MediaKind::Video) => Ok(("--video", path.to_path_buf())),
        Some(MediaKind::Audio) => Ok(("--audio", path.to_path_buf())),
        None => Err(AppError::InvalidInput(format!(
            "unsupported media file; use a video ({}) or an audio file ({})",
            VIDEO_EXTENSIONS.join(", "),
            AUDIO_EXTENSIONS.join(", ")
        ))),
    }
}

/// Whisper language codes: `en`, `es`, `haw`…
fn is_valid_language(code: &str) -> bool {
    (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase())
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
            resolution: Some("landscape".to_string()),
            example: None,
            media: None,
            transcribe: false,
            language: None,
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
        req.resolution = Some("portrait".into());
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

        // Media: no example, no resolution (the clip's own shape), no transcription.
        let clip = parent.join("clip.MOV");
        std::fs::write(&clip, "x").expect("write");
        req.example = None;
        req.resolution = None;
        req.install_skills = false;
        req.media = Some(clip.to_string_lossy().into_owned());
        let prepared = prepare(&req).expect("valid");
        let clip_arg = clip.to_string_lossy().into_owned();
        assert_eq!(
            prepared.args,
            ["init", "promo", "--non-interactive", "--video", clip_arg.as_str(), "--skip-transcribe", "--skip-skills"]
        );
        assert_eq!(prepared.timeout(CliLaunchKind::Direct), TIMEOUT_DIRECT);

        req.transcribe = true;
        req.language = Some("es".into());
        let prepared = prepare(&req).expect("valid");
        assert!(prepared.args.ends_with(&["--language".to_string(), "es".to_string(), "--skip-skills".to_string()]));
        assert_eq!(prepared.timeout(CliLaunchKind::Direct), TIMEOUT_TRANSCRIBE);

        req.language = Some("--model".into());
        assert!(prepare(&req).is_err(), "language must be a code");
        req.language = None;
        req.example = Some("warm-grain".into());
        assert!(prepare(&req).is_err(), "example and media together");
        req.example = None;
        req.media = Some(parent.join("notes.txt").to_string_lossy().into_owned());
        std::fs::write(parent.join("notes.txt"), "x").expect("write");
        assert!(prepare(&req).is_err(), "unsupported media");
        req.media = Some("relative/clip.mp4".into());
        assert!(prepare(&req).is_err(), "relative media path");
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn rejects_bad_targets() {
        let parent = temp_dir("targets");
        assert!(prepare(&request(Path::new("relative/dir"), "x")).is_err());
        assert!(prepare(&request(&parent.join("missing"), "x")).is_err());

        let mut bad_res = request(&parent, "x");
        bad_res.resolution = Some("8k".into());
        assert!(prepare(&bad_res).is_err());

        std::fs::create_dir_all(parent.join("full")).expect("mkdir");
        std::fs::write(parent.join("full/index.html"), "x").expect("write");
        assert!(prepare(&request(&parent, "full")).is_err(), "non-empty folder");

        std::fs::write(parent.join("file"), "x").expect("write");
        assert!(prepare(&request(&parent, "file")).is_err(), "existing file");

        std::fs::create_dir_all(parent.join("empty")).expect("mkdir");
        let prepared = prepare(&request(&parent, "empty")).expect("empty folder is fine");
        assert!(!prepared.target_is_new, "an existing folder is never removed");

        std::fs::create_dir_all(parent.join("finder")).expect("mkdir");
        std::fs::write(parent.join("finder/.DS_Store"), "x").expect("write");
        let prepared = prepare(&request(&parent, "finder")).expect(".DS_Store only is empty");
        assert_eq!(prepared.junk, [prepared.target.join(".DS_Store")]);
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn classifies_dropped_paths() {
        let parent = temp_dir("drop");
        let p = |rel: &str| parent.join(rel).to_string_lossy().into_owned();
        for dir in ["project", "empty", "finder", "full"] {
            std::fs::create_dir_all(parent.join(dir)).expect("mkdir");
        }
        std::fs::write(parent.join("project/hyperframes.json"), "{}").expect("write");
        std::fs::write(parent.join("finder/.DS_Store"), "x").expect("write");
        std::fs::write(parent.join("full/notes.txt"), "x").expect("write");
        for file in ["clip.mp4", "song.M4A", "notes.txt"] {
            std::fs::write(parent.join(file), "x").expect("write");
        }
        let kinds: Vec<DroppedKind> = ["project", "empty", "finder", "full", "clip.mp4", "song.M4A", "notes.txt", "gone"]
            .iter()
            .map(|rel| classify(&p(rel)).kind)
            .collect();
        assert_eq!(
            kinds,
            [
                DroppedKind::Project,
                DroppedKind::EmptyFolder,
                DroppedKind::EmptyFolder,
                DroppedKind::Folder,
                DroppedKind::Video,
                DroppedKind::Audio,
                DroppedKind::Other,
                DroppedKind::Other
            ]
        );
        let item = classify(&p("clip.mp4"));
        assert_eq!(item.name, "clip.mp4");
        assert_eq!(item.parent.as_deref(), Some(parent.to_string_lossy().as_ref()));
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn failed_runs_clean_up() {
        let parent = temp_dir("cleanup");
        std::fs::create_dir_all(parent.join("kept")).expect("mkdir");
        let prepared = prepare(&request(&parent, "kept")).expect("valid");
        std::fs::create_dir_all(parent.join("kept/compositions")).expect("mkdir");
        std::fs::write(parent.join("kept/index.html"), "x").expect("write");
        clean_up(&prepared);
        assert!(parent.join("kept").is_dir(), "a folder that existed is kept");
        assert_eq!(std::fs::read_dir(parent.join("kept")).map(|d| d.count()).ok(), Some(0));

        let prepared = prepare(&request(&parent, "fresh")).expect("valid");
        std::fs::create_dir_all(parent.join("fresh")).expect("mkdir");
        clean_up(&prepared);
        assert!(!parent.join("fresh").exists(), "a folder the run created is removed");
        let _ = std::fs::remove_dir_all(parent);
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
        req.resolution = Some("portrait".into());
        let prepared = prepare(&req).expect("valid");
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink_lines = lines.clone();
        let sink: LineSink = std::sync::Arc::new(move |line| {
            if let Ok(mut lines) = sink_lines.lock() {
                lines.push(line.to_string());
            }
        });
        run(&prepared, &cli, &entries, Some(sink)).await.expect("init");
        println!("progress lines: {:?}", lines.lock().map(|l| l.len()));
        let html = std::fs::read_to_string(prepared.target.join("index.html")).expect("index.html");
        assert!(html.contains("data-width=\"1080\""), "portrait canvas");
        println!("created {}", prepared.target.display());

        // A failing example download must not leave a folder behind.
        let mut bad = request(&parent, "broken");
        bad.example = Some("does-not-exist".into());
        let prepared = prepare(&bad).expect("valid");
        let err = run(&prepared, &cli, &entries, None).await.expect_err("unknown example");
        println!("expected failure: {err}");
        assert!(err.to_string().contains("not found"), "{err}");
        assert!(!prepared.target.exists(), "failed run removed its folder");

        // Starting from an audio file, without transcription.
        if let Ok(audio) = std::env::var("HF_TEST_AUDIO") {
            let mut from_audio = request(&parent, "from-audio");
            from_audio.resolution = None;
            from_audio.media = Some(audio);
            let prepared = prepare(&from_audio).expect("valid");
            run(&prepared, &cli, &entries, None).await.expect("init --audio");
            println!("created {}", prepared.target.display());
        }

        let _ = std::fs::remove_dir_all(parent);
    }
}
