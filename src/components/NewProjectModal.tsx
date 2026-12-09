import { useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { AlertCircle, FileAudio, FileVideo, FolderCheck, LayoutTemplate, Loader2, Sparkles, X } from "lucide-react";
import {
  api,
  errorMessage,
  mediaKindOf,
  onCreateProgress,
  pickDirectory,
  pickMediaFile,
  subscribe,
} from "../services/tauri";
import { toastError } from "../hooks/useToasts";
import type { CreateProjectRequest, ProjectResolution, ProjectView } from "../types";
import { PathField, Section, Toggle } from "./form";

/** "auto" = the video's own shape (no `--resolution`); only offered for videos. */
type Shape = "landscape" | "portrait" | "square" | "auto";
type Source = "template" | "media";
type Size = "" | "-1440p" | "-4k";

const SHAPES: { id: Exclude<Shape, "auto">; label: string; ratio: string; box: string }[] = [
  { id: "landscape", label: "Landscape", ratio: "16:9", box: "h-3.5 w-6" },
  { id: "portrait", label: "Portrait", ratio: "9:16", box: "h-6 w-3.5" },
  { id: "square", label: "Square", ratio: "1:1", box: "size-5" },
];

/** Whisper languages offered for transcription ("" = detect). */
const LANGUAGES: { id: string; label: string }[] = [
  { id: "", label: "Detect automatically" },
  { id: "en", label: "English" },
  { id: "es", label: "Español" },
  { id: "pt", label: "Português" },
  { id: "fr", label: "Français" },
  { id: "de", label: "Deutsch" },
  { id: "it", label: "Italiano" },
  { id: "ja", label: "日本語" },
  { id: "zh", label: "中文" },
];

const SIZES: { id: Size; label: string }[] = [
  { id: "", label: "1080p" },
  { id: "-1440p", label: "1440p" },
  { id: "-4k", label: "4K" },
];

const DIMENSIONS: Record<ProjectResolution, string> = {
  landscape: "1920 × 1080",
  portrait: "1080 × 1920",
  square: "1080 × 1080",
  "landscape-1440p": "2560 × 1440",
  "portrait-1440p": "1440 × 2560",
  "square-1440p": "1440 × 1440",
  "landscape-4k": "3840 × 2160",
  "portrait-4k": "2160 × 3840",
  "square-4k": "2160 × 2160",
};

/** Starters published in the HyperFrames registry (from `init --example`). */
const EXAMPLES: { id: string; label: string }[] = [
  { id: "blank", label: "Blank — empty canvas (works offline)" },
  { id: "decision-tree", label: "Decision tree" },
  { id: "kinetic-type", label: "Kinetic type" },
  { id: "nyt-graph", label: "NYT graph" },
  { id: "play-mode", label: "Play mode" },
  { id: "product-promo", label: "Product promo" },
  { id: "swiss-grid", label: "Swiss grid" },
  { id: "vignelli", label: "Vignelli" },
  { id: "warm-grain", label: "Warm grain" },
  { id: "__custom", label: "Other (type its name)…" },
];

const PREFS_KEY = "hfc.newProject";

interface Prefs {
  parentDir: string;
  shape: Exclude<Shape, "auto">;
  size: Size;
  tailwind: boolean;
  installSkills: boolean;
  startPreview: boolean;
  transcribe: boolean;
  language: string;
}

const DEFAULT_PREFS: Omit<Prefs, "parentDir"> = {
  shape: "landscape",
  size: "",
  tailwind: false,
  installSkills: false,
  startPreview: true,
  transcribe: false,
  language: "",
};

/** Values the form opens with (from drag & drop). `nonce` re-applies them to an open form. */
export interface NewProjectInitial {
  nonce: number;
  /** Create the project in this existing empty folder: parentDir + name, locked. */
  emptyFolder?: { parentDir: string; name: string };
  /** Location to create the project in. */
  parentDir?: string;
  /** Video or audio file to start from. */
  media?: string;
}

function loadPrefs(fallbackParent: string): Prefs {
  try {
    const stored = JSON.parse(window.localStorage.getItem(PREFS_KEY) ?? "{}") as Partial<Prefs>;
    return { ...DEFAULT_PREFS, parentDir: fallbackParent, ...stored };
  } catch {
    return { ...DEFAULT_PREFS, parentDir: fallbackParent };
  }
}

/** Same rules as `validate_name` in project_creator.rs (the backend has the final say). */
function nameProblem(raw: string): string | null {
  const name = raw.trim();
  if (!name) return null; // empty: just keep Create disabled
  if (name.length > 100) return "Too long.";
  if (/^[.-]/.test(name)) return "Cannot start with “.” or “-”.";
  if (name.endsWith(".")) return "Cannot end with “.”.";
  // eslint-disable-next-line no-control-regex
  const bad = name.match(/[/\\:*?"<>|\u0000-\u001f]/);
  if (bad) return `Cannot contain “${bad[0]}”.`;
  if (/^(con|prn|aux|nul|com\d|lpt\d)(\..*)?$/i.test(name)) return "Reserved name on Windows.";
  return null;
}

/** A project name from a file name: no extension, no characters the backend rejects. */
function nameFromFile(path: string): string {
  const base = path.split(/[\\/]/).pop() ?? "";
  return base
    .replace(/\.[^.]+$/, "")
    // eslint-disable-next-line no-control-regex
    .replace(/[/\\:*?"<>|\u0000-\u001f]+/g, "-")
    .replace(/^[.-]+|\.+$/g, "")
    .trim()
    .slice(0, 100);
}

function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

function parentOf(path: string): string {
  return path.replace(/[\\/]+$/, "").replace(/[\\/][^\\/]*$/, "");
}

function joinPath(dir: string, name: string): string {
  const sep = dir.includes("\\") && !dir.includes("/") ? "\\" : "/";
  return dir.replace(/[\\/]+$/, "") + sep + name;
}

interface NewProjectModalProps {
  open: boolean;
  onClose: () => void;
  projects: ProjectView[];
  onCreate: (request: CreateProjectRequest) => Promise<ProjectView>;
  initial?: NewProjectInitial | null;
}

export function NewProjectModal({ open, onClose, projects, onCreate, initial }: NewProjectModalProps) {
  if (!open) return null;
  return <NewProjectForm onClose={onClose} projects={projects} onCreate={onCreate} initial={initial} />;
}

function NewProjectForm({ onClose, projects, onCreate, initial }: Omit<NewProjectModalProps, "open">) {
  // Default location: where the last project was created, else next to the most recent project.
  const fallbackParent = useMemo(() => {
    const recent = [...projects].sort((a, b) => (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0))[0];
    return recent ? parentOf(recent.path) : "";
  }, [projects]);

  const [prefs, setPrefs] = useState<Prefs>(() => loadPrefs(fallbackParent));
  const [name, setName] = useState("");
  const [emptyFolder, setEmptyFolder] = useState<NewProjectInitial["emptyFolder"]>(undefined);
  const [source, setSource] = useState<Source>("template");
  const [example, setExample] = useState("blank");
  const [customExample, setCustomExample] = useState("");
  const [media, setMedia] = useState("");
  const [matchVideo, setMatchVideo] = useState(true);
  const [creating, setCreating] = useState(false);
  const [progress, setProgress] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!initial?.emptyFolder) nameRef.current?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- first render only
  }, []);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && !creating && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [creating, onClose]);

  // Drag & drop: apply what was dropped (also to a form that is already open).
  useEffect(() => {
    if (!initial || creating) return;
    setError(null);
    if (initial.emptyFolder) {
      setEmptyFolder(initial.emptyFolder);
      setName(initial.emptyFolder.name);
    }
    if (initial.parentDir) {
      setEmptyFolder(undefined);
      setPrefs((current) => ({ ...current, parentDir: initial.parentDir ?? current.parentDir }));
    }
    if (initial.media) chooseMedia(initial.media);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- re-run only for a new drop
  }, [initial?.nonce]);

  // `hyperframes init` output, shown while it runs (transcription can take a while).
  useEffect(() => (creating ? subscribe(() => onCreateProgress(setProgress)) : undefined), [creating]);

  const update = (patch: Partial<Prefs>) => setPrefs((current) => ({ ...current, ...patch }));
  const mediaKind = source === "media" ? mediaKindOf(media) : null;
  const autoShape = mediaKind === "video" && matchVideo;
  const resolution = `${prefs.shape}${prefs.size}` as ProjectResolution;
  const exampleId = example === "__custom" ? customExample.trim() : example;
  const parentDir = emptyFolder ? emptyFolder.parentDir : prefs.parentDir.trim();
  const problem = nameProblem(name);
  const target = name.trim() && parentDir ? joinPath(parentDir, name.trim()) : null;
  const sourceReady = source === "template" ? exampleId !== "" : mediaKind !== null;
  const canCreate = !creating && !problem && name.trim() !== "" && parentDir !== "" && sourceReady;

  function chooseMedia(path: string) {
    setSource("media");
    setMedia(path);
    setMatchVideo(true);
    setName((current) => (current.trim() ? current : nameFromFile(path)));
  }

  const browse = async () => {
    const dir = await pickDirectory("Create the project in…");
    if (dir) update({ parentDir: dir });
  };

  const browseMedia = async () => {
    const file = await pickMediaFile();
    if (file) chooseMedia(file);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!canCreate) return;
    setCreating(true);
    setProgress(null);
    setError(null);
    try {
      const fromMedia = source === "media";
      const project = await onCreate({
        parentDir,
        name: name.trim(),
        resolution: autoShape ? null : resolution,
        example: fromMedia || exampleId === "blank" ? null : exampleId,
        media: fromMedia ? media.trim() : null,
        transcribe: fromMedia && prefs.transcribe,
        language: fromMedia && prefs.transcribe && prefs.language ? prefs.language : null,
        tailwind: prefs.tailwind,
        installSkills: prefs.installSkills,
      });
      window.localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
      onClose();
      if (prefs.startPreview) {
        api.startPreview(project.id).catch((err: unknown) => toastError("Could not start preview", err));
      }
    } catch (err) {
      setError(errorMessage(err));
      setCreating(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-black/60 p-6 backdrop-blur-sm"
      onMouseDown={(event) => event.target === event.currentTarget && !creating && onClose()}
    >
      <form
        onSubmit={(event) => void submit(event)}
        className="flex max-h-full w-full max-w-xl flex-col overflow-hidden rounded-xl border border-zinc-800 bg-zinc-900 shadow-2xl"
      >
        <header className="flex items-center justify-between border-b border-zinc-800 px-5 py-3">
          <h2 className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
            <Sparkles className="size-4 text-emerald-400" /> New project
          </h2>
          <button
            type="button"
            onClick={onClose}
            disabled={creating}
            className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100 disabled:opacity-40"
          >
            <X className="size-4" />
          </button>
        </header>

        <div className="min-h-0 flex-1 overflow-y-auto">
          {/* A fieldset cannot scroll inside a flex column; the wrapper does. */}
          <fieldset disabled={creating} className="m-0 min-w-0 space-y-5 border-0 px-5 py-4">
          <Section title="Project">
            <label className="block space-y-1">
              <span className="text-xs text-zinc-400">Name</span>
              <input
                ref={nameRef}
                value={name}
                onChange={(event) => setName(event.target.value)}
                readOnly={emptyFolder !== undefined}
                title={emptyFolder ? "The folder's name; press Change to pick another location" : undefined}
                placeholder="my-video"
                spellCheck={false}
                className={`w-full rounded-md border bg-zinc-950 px-2.5 py-1.5 text-sm text-zinc-100 outline-none placeholder:text-zinc-600 ${
                  problem ? "border-red-700 focus:border-red-600" : "border-zinc-800 focus:border-emerald-600"
                } ${emptyFolder ? "cursor-default text-zinc-400 focus:border-zinc-800" : ""}`}
              />
              {problem && <span className="block text-[11px] text-red-400">{problem}</span>}
            </label>
            {emptyFolder ? (
              <div className="flex items-start gap-2.5 rounded-lg border border-emerald-900/60 bg-emerald-950/20 px-3 py-2.5">
                <FolderCheck className="mt-0.5 size-4 shrink-0 text-emerald-400" />
                <div className="min-w-0 flex-1">
                  <p className="text-sm text-zinc-200">Created in this empty folder</p>
                  <p className="truncate font-mono text-[11px] text-zinc-500" title={target ?? undefined}>
                    {target}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => {
                    setEmptyFolder(undefined);
                    update({ parentDir: emptyFolder.parentDir });
                  }}
                  className="shrink-0 text-xs text-zinc-400 hover:text-zinc-100"
                >
                  Change
                </button>
              </div>
            ) : (
              <>
                <PathField
                  label="Location"
                  placeholder="Choose the folder that will contain the project"
                  value={prefs.parentDir}
                  onChange={(value) => update({ parentDir: value })}
                  onBrowse={() => void browse()}
                />
                <p className="truncate font-mono text-[11px] text-zinc-500" title={target ?? undefined}>
                  {target ? `→ ${target}` : "The project folder is created inside the location."}
                </p>
              </>
            )}
          </Section>

          <Section title="Canvas">
            <div className={`grid gap-2 ${mediaKind === "video" ? "grid-cols-4" : "grid-cols-3"}`}>
              {mediaKind === "video" && (
                <ShapeCard
                  label="Match video"
                  ratio="Own shape"
                  box="h-4 w-5 border-dashed"
                  active={autoShape}
                  compact
                  onClick={() => setMatchVideo(true)}
                />
              )}
              {SHAPES.map((shape) => (
                <ShapeCard
                  key={shape.id}
                  label={shape.label}
                  ratio={shape.ratio}
                  box={shape.box}
                  active={!autoShape && prefs.shape === shape.id}
                  compact={mediaKind === "video"}
                  onClick={() => {
                    setMatchVideo(false);
                    update({ shape: shape.id });
                  }}
                />
              ))}
            </div>
            {autoShape ? (
              <p className="text-[11px] text-zinc-500">
                The canvas takes the video's shape, 1080 px on its short side.
              </p>
            ) : (
              <div className="flex items-center gap-3">
                <div className="flex rounded-md border border-zinc-800 p-0.5">
                  {SIZES.map((size) => (
                    <button
                      key={size.label}
                      type="button"
                      onClick={() => update({ size: size.id })}
                      aria-pressed={prefs.size === size.id}
                      className={`rounded px-2.5 py-1 text-xs transition ${
                        prefs.size === size.id ? "bg-zinc-800 text-zinc-50" : "text-zinc-400 hover:text-zinc-100"
                      }`}
                    >
                      {size.label}
                    </button>
                  ))}
                </div>
                <span className="font-mono text-xs text-zinc-400">{DIMENSIONS[resolution]} px</span>
              </div>
            )}
          </Section>

          <Section title="Start from">
            <div className="grid grid-cols-2 gap-1 rounded-lg border border-zinc-800 p-1">
              <SourceTab
                active={source === "template"}
                onClick={() => setSource("template")}
                icon={<LayoutTemplate className="size-4" />}
                label="A template"
              />
              <SourceTab
                active={source === "media"}
                onClick={() => setSource("media")}
                icon={<FileVideo className="size-4" />}
                label="A video or audio file"
              />
            </div>

            {source === "template" ? (
              <>
                <select
                  value={example}
                  onChange={(event) => setExample(event.target.value)}
                  className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-sm text-zinc-200 outline-none focus:border-emerald-600"
                >
                  {EXAMPLES.map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.label}
                    </option>
                  ))}
                </select>
                {example === "__custom" && (
                  <input
                    value={customExample}
                    onChange={(event) => setCustomExample(event.target.value.toLowerCase())}
                    placeholder="example-name"
                    spellCheck={false}
                    className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-200 outline-none placeholder:text-zinc-600 focus:border-emerald-600"
                  />
                )}
                {example !== "blank" && (
                  <p className="text-[11px] text-zinc-500">Examples are downloaded from the HyperFrames registry.</p>
                )}
              </>
            ) : (
              <>
                {media ? (
                  <div className="flex items-center gap-2.5 rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-2">
                    {mediaKind === "audio" ? (
                      <FileAudio className="size-4 shrink-0 text-sky-400" />
                    ) : (
                      <FileVideo className="size-4 shrink-0 text-sky-400" />
                    )}
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-sm text-zinc-200">{baseName(media)}</p>
                      <p className="truncate font-mono text-[11px] text-zinc-500" title={media}>
                        {mediaKind ? parentOf(media) : "Unsupported file: use MP4, WebM, MOV, MP3, WAV or M4A."}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => void browseMedia()}
                      className="shrink-0 text-xs text-zinc-400 hover:text-zinc-100"
                    >
                      Change
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    onClick={() => void browseMedia()}
                    className="flex w-full flex-col items-center gap-1 rounded-lg border border-dashed border-zinc-700 px-3 py-4 text-zinc-400 transition hover:border-zinc-500 hover:text-zinc-200"
                  >
                    <FileVideo className="size-5" />
                    <span className="text-sm">Choose a file…</span>
                    <span className="text-[11px] text-zinc-500">
                      or drop it on the window · MP4, WebM, MOV, MP3, WAV, M4A
                    </span>
                  </button>
                )}
                <p className="text-[11px] text-zinc-500">
                  The file is copied into the project and placed on the timeline.
                </p>
                <Toggle
                  label="Transcribe the speech"
                  hint="Word timings for captions, with whisper. The first time it downloads about 1 GB and can take a few minutes."
                  checked={prefs.transcribe}
                  onChange={(checked) => update({ transcribe: checked })}
                />
                {prefs.transcribe && (
                  <label className="ml-7 flex items-center gap-2 text-xs text-zinc-400">
                    Language
                    <select
                      value={prefs.language}
                      onChange={(event) => update({ language: event.target.value })}
                      className="rounded-md border border-zinc-800 bg-zinc-950 px-2 py-1 text-xs text-zinc-200 outline-none focus:border-emerald-600"
                    >
                      {LANGUAGES.map((language) => (
                        <option key={language.id} value={language.id}>
                          {language.label}
                        </option>
                      ))}
                    </select>
                  </label>
                )}
              </>
            )}
          </Section>

          <Section title="Options">
            <Toggle
              label="Add Tailwind CSS"
              checked={prefs.tailwind}
              onChange={(checked) => update({ tailwind: checked })}
            />
            <Toggle
              label="Install the HyperFrames skills for AI agents"
              hint="Global install (~/.claude/skills, ~/.agents/skills) so agents like Claude Code can edit the video."
              checked={prefs.installSkills}
              onChange={(checked) => update({ installSkills: checked })}
            />
          </Section>
          </fieldset>
        </div>

        {error && (
          <div className="selectable mx-5 mb-3 flex max-h-28 gap-2 overflow-y-auto rounded-lg border border-red-900/70 bg-red-950/40 p-3 text-xs text-red-300">
            <AlertCircle className="mt-px size-4 shrink-0" />
            <span className="break-words">{error}</span>
          </div>
        )}

        <footer className="flex items-center gap-2 border-t border-zinc-800 px-5 py-3">
          {creating ? (
            <p className="mr-auto min-w-0 truncate font-mono text-[11px] text-zinc-400" title={progress ?? undefined}>
              {progress ?? "Running hyperframes init…"}
            </p>
          ) : (
          <label className="mr-auto flex cursor-pointer items-center gap-2 text-sm text-zinc-300">
            <input
              type="checkbox"
              checked={prefs.startPreview}
              disabled={creating}
              onChange={(event) => update({ startPreview: event.target.checked })}
              className="size-4 accent-emerald-500"
            />
            Start preview when ready
          </label>
          )}
          <button
            type="button"
            onClick={onClose}
            disabled={creating}
            className="rounded-md px-3 py-1.5 text-sm text-zinc-400 transition hover:text-zinc-100 disabled:opacity-40"
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={!canCreate}
            className="inline-flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-sm font-medium text-white transition hover:bg-emerald-500 disabled:cursor-not-allowed disabled:opacity-40"
          >
            {creating ? <Loader2 className="size-4 animate-spin" /> : <Sparkles className="size-4" />}
            {creating ? "Creating…" : "Create project"}
          </button>
        </footer>
      </form>
    </div>
  );
}

function ShapeCard({
  label,
  ratio,
  box,
  active,
  compact,
  onClick,
}: {
  label: string;
  ratio: string;
  box: string;
  active: boolean;
  /** Icon above the text, for four cards in a row. */
  compact?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-pressed={active}
      className={`flex rounded-lg border transition ${
        compact ? "flex-col items-center gap-1 px-2 py-2 text-center" : "items-center gap-3 px-3 py-2 text-left"
      } ${
        active
          ? "border-emerald-600 bg-emerald-950/30 text-zinc-100"
          : "border-zinc-800 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
      }`}
    >
      <span className="flex size-6 shrink-0 items-center justify-center">
        <span className={`${box} rounded-[3px] border-2 ${active ? "border-emerald-400" : "border-zinc-500"}`} />
      </span>
      <span className="min-w-0 max-w-full">
        <span className="block truncate text-sm">{label}</span>
        <span className="block truncate text-[11px] text-zinc-500">{ratio}</span>
      </span>
    </button>
  );
}

function SourceTab({
  active,
  onClick,
  icon,
  label,
}: {
  active: boolean;
  onClick: () => void;
  icon: ReactNode;
  label: string;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-pressed={active}
      className={`flex items-center justify-center gap-2 rounded-md px-3 py-1.5 text-sm transition ${
        active ? "bg-zinc-800 text-zinc-50" : "text-zinc-400 hover:text-zinc-100"
      }`}
    >
      {icon}
      {label}
    </button>
  );
}
