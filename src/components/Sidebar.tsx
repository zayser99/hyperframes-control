import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  FolderOpen,
  FolderPlus,
  Ghost,
  Pencil,
  Plus,
  Settings,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import type { ProcessStatus, ProjectView } from "../types";
import { STATUS_LABEL, StatusDot } from "./StatusDot";

interface SidebarProps {
  projects: ProjectView[];
  /** Aggregated process status per project id (missing = idle). */
  statuses: Record<string, ProcessStatus>;
  activeProjectId: string | null;
  loading: boolean;
  onSelect: (id: string) => void;
  onAdd: () => void;
  /** Opens the New project form (`hyperframes init`). */
  onCreate: () => void;
  onRename: (id: string, name: string) => Promise<boolean>;
  onRemove: (id: string) => void;
  onReveal: (id: string) => void;
  onOpenSettings: () => void;
  /** Unmanaged hyperframes processes that will not exit on their own. */
  orphanCount: number;
  /** Self-terminating helper processes (shown, but not alarming). */
  helperCount: number;
  onOpenOrphans: () => void;
  /** System check state for the footer entry's dot. */
  systemStatus: "ok" | "issues" | "checking" | "unknown";
  onOpenSystemCheck: () => void;
}

export function Sidebar({
  projects,
  statuses,
  activeProjectId,
  loading,
  onSelect,
  onAdd,
  onCreate,
  onRename,
  onRemove,
  onReveal,
  onOpenSettings,
  orphanCount,
  helperCount,
  onOpenOrphans,
  systemStatus,
  onOpenSystemCheck,
}: SidebarProps) {
  return (
    <aside className="flex h-full w-64 shrink-0 flex-col border-r border-zinc-800/80 bg-zinc-900/40">
      <header className="flex items-center gap-2 px-4 pt-4 pb-3">
        <img src="/logo.png" alt="" className="size-5 rounded-[5px]" draggable={false} />
        <span className="text-sm font-semibold tracking-tight text-zinc-100">HyperFrames Control</span>
      </header>

      <div className="flex items-center justify-between px-4 pb-2">
        <span className="text-[11px] font-medium tracking-wider text-zinc-500 uppercase">Projects</span>
        <div className="flex items-center gap-0.5">
          <button
            type="button"
            onClick={onCreate}
            title="New project"
            className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
          >
            <Plus className="size-4" />
          </button>
          <button
            type="button"
            onClick={onAdd}
            title="Add existing project folder"
            className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
          >
            <FolderPlus className="size-4" />
          </button>
        </div>
      </div>

      <nav className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        {loading ? (
          <p className="px-2 py-3 text-xs text-zinc-500">Loading…</p>
        ) : projects.length === 0 ? (
          <div className="mx-2 mt-2 rounded-lg border border-dashed border-zinc-800 p-4 text-center">
            <p className="text-xs text-zinc-400">No projects yet.</p>
            <div className="mt-3 flex flex-col items-center gap-1.5">
              <button
                type="button"
                onClick={onCreate}
                className="inline-flex items-center gap-1.5 rounded-md bg-zinc-800 px-2.5 py-1.5 text-xs font-medium text-zinc-100 transition hover:bg-zinc-700"
              >
                <Plus className="size-3.5" /> New project
              </button>
              <button
                type="button"
                onClick={onAdd}
                className="inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs text-zinc-400 transition hover:text-zinc-100"
              >
                <FolderPlus className="size-3.5" /> Add existing folder
              </button>
            </div>
          </div>
        ) : (
          <ul className="space-y-0.5">
            {projects.map((project) => (
              <ProjectItem
                key={project.id}
                project={project}
                status={statuses[project.id] ?? "idle"}
                active={project.id === activeProjectId}
                onSelect={onSelect}
                onRename={onRename}
                onRemove={onRemove}
                onReveal={onReveal}
              />
            ))}
          </ul>
        )}
      </nav>

      <footer className="space-y-0.5 border-t border-zinc-800/80 p-2">
        <button
          type="button"
          onClick={onOpenSystemCheck}
          title="Node.js, FFmpeg, Chrome… (hyperframes doctor)"
          className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-sm text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
        >
          <ShieldCheck className={`size-4 ${systemStatus === "issues" ? "text-amber-400" : ""}`} /> System check
          {systemStatus === "issues" ? (
            <span className="ml-auto rounded-full bg-amber-500/20 px-1.5 text-xs font-medium text-amber-300">Fix</span>
          ) : systemStatus === "ok" ? (
            <span className="ml-auto size-1.5 rounded-full bg-emerald-500" title="Everything is installed" />
          ) : systemStatus === "checking" ? (
            <span className="ml-auto size-1.5 animate-pulse rounded-full bg-zinc-500" title="Checking…" />
          ) : null}
        </button>
        <button
          type="button"
          onClick={onOpenOrphans}
          title="hyperframes processes not started by this app"
          className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-sm text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
        >
          <Ghost className={`size-4 ${orphanCount > 0 ? "text-amber-400" : ""}`} /> Orphan processes
          {orphanCount > 0 ? (
            <span className="ml-auto rounded-full bg-amber-500/20 px-1.5 text-xs font-medium text-amber-300 tabular-nums">
              {orphanCount}
            </span>
          ) : helperCount > 0 ? (
            <span className="ml-auto text-xs text-zinc-600 tabular-nums" title="Helpers that exit on their own">
              {helperCount}
            </span>
          ) : null}
        </button>
        <button
          type="button"
          onClick={onOpenSettings}
          className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-sm text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
        >
          <Settings className="size-4" /> Settings
        </button>
      </footer>
    </aside>
  );
}

interface ProjectItemProps {
  project: ProjectView;
  status: ProcessStatus;
  active: boolean;
  onSelect: (id: string) => void;
  onRename: (id: string, name: string) => Promise<boolean>;
  onRemove: (id: string) => void;
  onReveal: (id: string) => void;
}

function ProjectItem({ project, status, active, onSelect, onRename, onRemove, onReveal }: ProjectItemProps) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(project.name);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (editing) inputRef.current?.select();
  }, [editing]);

  const startEditing = () => {
    setDraft(project.name);
    setEditing(true);
  };

  const commit = async () => {
    const name = draft.trim();
    if (!name || name === project.name) {
      setEditing(false);
      return;
    }
    if (await onRename(project.id, name)) setEditing(false);
  };

  return (
    <li>
      <div
        role="button"
        tabIndex={0}
        onClick={() => !editing && onSelect(project.id)}
        onKeyDown={(event) => {
          if (!editing && (event.key === "Enter" || event.key === " ")) onSelect(project.id);
        }}
        onDoubleClick={startEditing}
        className={`group flex cursor-default items-center gap-2 rounded-md px-2 py-1.5 transition ${
          active ? "bg-zinc-800 text-zinc-50" : "text-zinc-300 hover:bg-zinc-800/50"
        }`}
      >
        <span title={STATUS_LABEL[status]} className="flex">
          <StatusDot status={status} />
        </span>

        <div className="min-w-0 flex-1">
          {editing ? (
            <input
              ref={inputRef}
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              onBlur={() => void commit()}
              onKeyDown={(event) => {
                if (event.key === "Enter") void commit();
                if (event.key === "Escape") setEditing(false);
              }}
              onClick={(event) => event.stopPropagation()}
              maxLength={120}
              className="w-full rounded bg-zinc-950 px-1 py-0.5 text-sm text-zinc-100 outline-none ring-1 ring-emerald-500/60"
            />
          ) : (
            <p className="truncate text-sm">{project.name}</p>
          )}
          <p className="truncate text-[11px] text-zinc-500" title={project.path}>
            {project.path}
          </p>
        </div>

        {!project.exists && (
          <span title="Folder not found on disk">
            <AlertTriangle className="size-3.5 shrink-0 text-amber-400" />
          </span>
        )}

        {!editing && (
          <div className="hidden shrink-0 items-center gap-0.5 group-hover:flex">
            <IconButton title="Rename" onClick={startEditing}>
              <Pencil className="size-3.5" />
            </IconButton>
            <IconButton title="Open folder" onClick={() => onReveal(project.id)}>
              <FolderOpen className="size-3.5" />
            </IconButton>
            <IconButton title="Remove from list" onClick={() => onRemove(project.id)} danger>
              <Trash2 className="size-3.5" />
            </IconButton>
          </div>
        )}
      </div>
    </li>
  );
}

function IconButton({
  title,
  onClick,
  danger = false,
  children,
}: {
  title: string;
  onClick: () => void;
  danger?: boolean;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      title={title}
      onClick={(event) => {
        event.stopPropagation();
        onClick();
      }}
      className={`rounded p-1 text-zinc-500 transition hover:bg-zinc-700 ${
        danger ? "hover:text-red-400" : "hover:text-zinc-100"
      }`}
    >
      {children}
    </button>
  );
}
