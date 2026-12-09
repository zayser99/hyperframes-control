// "Open with…": a split button that opens the project in the last used app, with
// a menu of every app found on this computer (file manager, editors, terminals,
// Claude Code).

import { useEffect, useRef, useState, type ReactNode } from "react";
import { Bot, ChevronDown, Code2, FolderOpen, SquareTerminal } from "lucide-react";
import { api } from "../services/tauri";
import { toastError } from "../hooks/useToasts";
import type { OpenTarget, OpenTargetKind } from "../types";

const LAST_TARGET_KEY = "hfc.openWith";

const KIND_ICON: Record<OpenTargetKind, (className: string) => ReactNode> = {
  files: (className) => <FolderOpen className={className} />,
  editor: (className) => <Code2 className={className} />,
  terminal: (className) => <SquareTerminal className={className} />,
  agent: (className) => <Bot className={className} />,
};

const KIND_ORDER: OpenTargetKind[] = ["editor", "agent", "terminal", "files"];

/** Detected once per session; refreshed in the background whenever the menu opens. */
let cachedTargets: OpenTarget[] | null = null;

function useOpenTargets(): [OpenTarget[], () => void] {
  const [targets, setTargets] = useState<OpenTarget[]>(cachedTargets ?? []);
  const refresh = () => {
    api
      .listOpenTargets()
      .then((list) => {
        cachedTargets = list;
        setTargets(list);
      })
      .catch(() => {});
  };
  useEffect(() => {
    if (!cachedTargets) refresh();
  }, []);
  return [targets, refresh];
}

/** The last used target, else the first editor, else the file manager. */
function preferredTarget(targets: OpenTarget[]): OpenTarget | undefined {
  const last = window.localStorage.getItem(LAST_TARGET_KEY);
  return (
    targets.find((t) => t.id === last) ?? targets.find((t) => t.kind === "editor") ?? targets[0]
  );
}

export function OpenWithButton({ projectId, disabled }: { projectId: string; disabled?: boolean }) {
  const [targets, refresh] = useOpenTargets();
  const [menuOpen, setMenuOpen] = useState(false);
  const [lastId, setLastId] = useState(() => window.localStorage.getItem(LAST_TARGET_KEY));
  const rootRef = useRef<HTMLDivElement>(null);
  const primary = preferredTarget(targets);

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (event: MouseEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setMenuOpen(false);
    };
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && setMenuOpen(false);
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  const openWith = (target: OpenTarget) => {
    setMenuOpen(false);
    window.localStorage.setItem(LAST_TARGET_KEY, target.id);
    setLastId(target.id);
    api.openProjectIn(projectId, target.id).catch((err: unknown) => toastError(`Could not open ${target.label}`, err));
  };

  if (!primary) return null;
  const sorted = [...targets].sort((a, b) => KIND_ORDER.indexOf(a.kind) - KIND_ORDER.indexOf(b.kind));

  return (
    <div ref={rootRef} className="relative flex shrink-0">
      <button
        type="button"
        onClick={() => openWith(primary)}
        disabled={disabled}
        title={`Open the project folder in ${primary.label}`}
        className="inline-flex items-center gap-1.5 rounded-l-md border border-zinc-800 bg-zinc-900 px-2.5 py-1 text-xs text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-40"
      >
        {KIND_ICON[primary.kind]("size-3.5 text-zinc-400")}
        Open in {primary.label}
      </button>
      <button
        type="button"
        onClick={() => {
          if (!menuOpen) refresh();
          setMenuOpen((open) => !open);
        }}
        disabled={disabled}
        title="Open with…"
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        className="rounded-r-md border border-l-0 border-zinc-800 bg-zinc-900 px-1.5 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100 disabled:opacity-40"
      >
        <ChevronDown className="size-3.5" />
      </button>

      {menuOpen && (
        <div
          role="menu"
          className="absolute top-full right-0 z-30 mt-1 w-56 overflow-hidden rounded-lg border border-zinc-800 bg-zinc-900 py-1 shadow-xl"
        >
          <p className="px-3 pt-1 pb-1.5 text-[11px] font-medium tracking-wider text-zinc-500 uppercase">Open with</p>
          {sorted.map((target, index) => (
            <div key={target.id}>
              {index > 0 && sorted[index - 1].kind !== target.kind && <div className="my-1 border-t border-zinc-800" />}
              <button
                type="button"
                role="menuitem"
                onClick={() => openWith(target)}
                className="flex w-full items-center gap-2.5 px-3 py-1.5 text-left text-sm text-zinc-200 transition hover:bg-zinc-800"
              >
                {KIND_ICON[target.kind]("size-4 text-zinc-400")}
                <span className="flex-1">{target.label}</span>
                {target.id === lastId && <span className="text-[10px] text-zinc-500">last used</span>}
              </button>
            </div>
          ))}
          {!targets.some((t) => t.kind === "agent") && (
            <p className="border-t border-zinc-800 px-3 pt-2 pb-1.5 text-[11px] text-zinc-500">
              Install Claude Code to open the project with an AI agent.
            </p>
          )}
        </div>
      )}
    </div>
  );
}
