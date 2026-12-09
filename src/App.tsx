import { useEffect, useMemo, useState, type ReactNode } from "react";
import { AlertTriangle, FolderOpen, FolderPlus, Plus } from "lucide-react";
import { ControlBar } from "./components/ControlBar";
import { DropOverlay } from "./components/DropOverlay";
import { LogConsole } from "./components/LogConsole";
import { NewProjectModal, type NewProjectInitial } from "./components/NewProjectModal";
import { OpenWithButton } from "./components/OpenWithButton";
import { OrphanPanel } from "./components/OrphanPanel";
import { Sidebar } from "./components/Sidebar";
import { SettingsModal } from "./components/SettingsModal";
import { SystemCheckModal } from "./components/SystemCheckModal";
import { Toaster } from "./components/Toaster";
import {
  aggregateStatus,
  useAllProcesses,
  useProcessEvents,
  useProjectLogs,
  useProjectProcesses,
} from "./hooks/useProcessEvents";
import { useFileDrop } from "./hooks/useFileDrop";
import { useOrphans } from "./hooks/useOrphans";
import { summary, useStartupSystemCheck, useSystemCheck } from "./hooks/useSystemCheck";
import { pushToast } from "./hooks/useToasts";
import { onAppError } from "./services/tauri";
import { useProjects } from "./hooks/useProjects";
import type { DroppedItem, ProcessStatus, ProjectView } from "./types";

/** Default port of `hyperframes preview` (from `hyperframes preview --help`). */
const DEFAULT_PREVIEW_PORT = 3002;
/** Set once the System check has been shown (it opens by itself on first launch). */
const SYSTEM_CHECK_SEEN_KEY = "hfc.systemCheckSeen";

function App() {
  useProcessEvents();
  const projects = useProjects();
  const allProcesses = useAllProcesses();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [orphansOpen, setOrphansOpen] = useState(false);
  const [newProjectOpen, setNewProjectOpen] = useState(false);
  const [newProjectInitial, setNewProjectInitial] = useState<NewProjectInitial | null>(null);
  const [systemCheckOpen, setSystemCheckOpen] = useState(
    () => window.localStorage.getItem(SYSTEM_CHECK_SEEN_KEY) === null,
  );
  const orphans = useOrphans(orphansOpen);
  useStartupSystemCheck();
  const systemCheck = useSystemCheck();

  const openNewProject = (initial: NewProjectInitial | null = null) => {
    setNewProjectInitial(initial);
    setNewProjectOpen(true);
  };

  const closeSystemCheck = () => {
    window.localStorage.setItem(SYSTEM_CHECK_SEEN_KEY, "1");
    setSystemCheckOpen(false);
  };

  // Drag & drop: projects are added; an empty folder, a folder or a media file
  // opens New project filled in (or updates the form that is already open).
  const handleDrop = (items: DroppedItem[]) => {
    const dropped = items.filter((item) => item.kind === "project");
    if (dropped.length > 0) {
      void projects.addProjectPaths(dropped.map((item) => item.path));
      return;
    }
    const item = items.find((candidate) => candidate.kind !== "other");
    const nonce = Date.now();
    if (!item) {
      pushToast("info", "Nothing to do with that", "Drop a project folder, an empty folder, or a video or audio file.");
    } else if (item.kind === "emptyFolder" && item.parent) {
      openNewProject({ nonce, emptyFolder: { parentDir: item.parent, name: item.name } });
    } else if (item.kind === "folder") {
      openNewProject({ nonce, parentDir: item.path });
    } else if (item.kind === "video" || item.kind === "audio") {
      openNewProject({ nonce, media: item.path });
    }
  };
  const dragItems = useFileDrop(handleDrop);

  // Errors from native actions (tray menu) surface as toasts.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void onAppError(({ title, message }) => pushToast("error", title, message)).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // ⌘, / Ctrl+, opens Settings.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key === ",") {
        event.preventDefault();
        setSettingsOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const statuses = useMemo(() => {
    const result: Record<string, ProcessStatus> = {};
    for (const [projectId, processes] of Object.entries(allProcesses)) {
      result[projectId] = aggregateStatus(processes);
    }
    return result;
  }, [allProcesses]);

  return (
    <div className="flex h-full">
      <Sidebar
        projects={projects.projects}
        statuses={statuses}
        activeProjectId={projects.activeProject?.id ?? null}
        loading={projects.loading}
        onSelect={(id) => void projects.selectProject(id)}
        onAdd={() => void projects.addProjectFromPicker()}
        onCreate={() => openNewProject()}
        onRename={projects.renameProject}
        onRemove={(id) => void projects.removeProject(id)}
        onReveal={(id) => void projects.revealProject(id)}
        onOpenSettings={() => setSettingsOpen(true)}
        orphanCount={orphans.activeCount}
        helperCount={orphans.orphans.length - orphans.activeCount}
        onOpenOrphans={() => setOrphansOpen(true)}
        systemStatus={summary(systemCheck.state)}
        onOpenSystemCheck={() => setSystemCheckOpen(true)}
      />

      <main className="flex min-w-0 flex-1 flex-col">
        {projects.activeProject ? (
          <ProjectWorkspace
            project={projects.activeProject}
            onReveal={() => void projects.revealProject(projects.activeProject!.id)}
            onSetPort={(port) => projects.setProjectPort(projects.activeProject!.id, port)}
          />
        ) : (
          <EmptyWorkspace
            loading={projects.loading}
            onAdd={() => void projects.addProjectFromPicker()}
            onCreate={() => openNewProject()}
          />
        )}
      </main>

      <SettingsModal open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      <NewProjectModal
        open={newProjectOpen}
        onClose={() => setNewProjectOpen(false)}
        projects={projects.projects}
        onCreate={projects.createProject}
        initial={newProjectInitial}
      />
      <SystemCheckModal
        open={systemCheckOpen}
        onClose={closeSystemCheck}
        onOpenSettings={() => {
          closeSystemCheck();
          setSettingsOpen(true);
        }}
      />
      <OrphanPanel
        open={orphansOpen}
        onClose={() => setOrphansOpen(false)}
        orphans={orphans}
        projects={projects.projects}
      />
      <DropOverlay items={dragItems} />
      <Toaster />
    </div>
  );
}

function EmptyWorkspace({ loading, onAdd, onCreate }: { loading: boolean; onAdd: () => void; onCreate: () => void }) {
  if (loading) return null;
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 text-center">
      <p className="text-sm text-zinc-400">Create a new HyperFrames project, or add one you already have.</p>
      <p className="-mt-1 text-xs text-zinc-600">
        You can also drop a project folder, an empty folder, or a video or audio file on the window.
      </p>
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={onCreate}
          className="inline-flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-sm font-medium text-white transition hover:bg-emerald-500"
        >
          <Plus className="size-4" /> New project
        </button>
        <button
          type="button"
          onClick={onAdd}
          className="inline-flex items-center gap-1.5 rounded-md border border-zinc-700 px-3 py-1.5 text-sm text-zinc-200 transition hover:bg-zinc-800"
        >
          <FolderPlus className="size-4" /> Add existing folder
        </button>
      </div>
    </div>
  );
}

function ProjectWorkspace({
  project,
  onReveal,
  onSetPort,
}: {
  project: ProjectView;
  onReveal: () => void;
  onSetPort: (port: number | null) => Promise<boolean>;
}) {
  const processes = useProjectProcesses(project.id);
  const logs = useProjectLogs(project.id);
  return (
    <>
      <header className="flex items-start justify-between gap-4 border-b border-zinc-800/80 px-6 py-4">
        <div className="min-w-0">
          <h1 className="truncate text-lg font-semibold text-zinc-50">{project.name}</h1>
          <button
            type="button"
            onClick={onReveal}
            title="Open folder"
            className="selectable mt-0.5 inline-flex max-w-full items-center gap-1.5 truncate font-mono text-xs text-zinc-500 hover:text-zinc-300"
          >
            <FolderOpen className="size-3.5 shrink-0" />
            <span className="truncate">{project.path}</span>
          </button>
        </div>
        <div className="flex shrink-0 items-center gap-3">
          <OpenWithButton projectId={project.id} disabled={!project.exists} />
          <PortField key={project.id} value={project.preferredPort} onSave={onSetPort} />
        </div>
      </header>

      {!project.exists && (
        <Banner>This folder no longer exists on disk. Remove it or restore the directory.</Banner>
      )}
      {project.exists && !project.looksLikeProject && (
        <Banner>No index.html or hyperframes.json found here; HyperFrames commands may fail.</Banner>
      )}

      <ControlBar project={project} processes={processes} />
      <LogConsole projectId={project.id} logs={logs} />
    </>
  );
}

function PortField({
  value,
  onSave,
}: {
  value: number | null;
  onSave: (port: number | null) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState(value?.toString() ?? "");
  useEffect(() => setDraft(value?.toString() ?? ""), [value]);

  const commit = async () => {
    const trimmed = draft.trim();
    const port = trimmed === "" ? null : Number(trimmed);
    if (port === value) return;
    if (port !== null && (!Number.isInteger(port) || port < 1024 || port > 65535)) {
      setDraft(value?.toString() ?? "");
      return;
    }
    if (!(await onSave(port))) setDraft(value?.toString() ?? "");
  };

  return (
    <label className="flex shrink-0 items-center gap-2 text-xs text-zinc-500">
      Port
      <input
        value={draft}
        inputMode="numeric"
        placeholder={String(DEFAULT_PREVIEW_PORT)}
        onChange={(event) => setDraft(event.target.value.replace(/[^0-9]/g, ""))}
        onBlur={() => void commit()}
        onKeyDown={(event) => event.key === "Enter" && (event.target as HTMLInputElement).blur()}
        className="w-20 rounded-md border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono text-zinc-200 outline-none placeholder:text-zinc-600 focus:border-emerald-600"
      />
    </label>
  );
}

function Banner({ children }: { children: ReactNode }) {
  return (
    <div className="flex items-center gap-2 border-b border-amber-900/50 bg-amber-950/30 px-6 py-2 text-xs text-amber-300">
      <AlertTriangle className="size-3.5 shrink-0" />
      {children}
    </div>
  );
}

export default App;
