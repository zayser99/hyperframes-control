// Process state & log stores fed by the backend `process-status` / `process-log` events.
//
// Both stores live outside React (useSyncExternalStore) so high-frequency log
// batches only re-render the components subscribed to the affected project.

import { useEffect, useSyncExternalStore } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { api, onProcessLog, onProcessStatus } from "../services/tauri";
import type { LogLine, ProcessKind, ProcessSnapshot, ProcessStatus } from "../types";
import { toastError } from "./useToasts";

/** Max lines kept per project and channel (preview / check / render). */
export const MAX_LINES_PER_CHANNEL = 2000;

export const PROCESS_KINDS: readonly ProcessKind[] = ["preview", "check", "render"];

// ---------------------------------------------------------------------------
// Tiny store helper
// ---------------------------------------------------------------------------

function createSignal() {
  const listeners = new Set<() => void>();
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    notify() {
      listeners.forEach((listener) => listener());
    },
  };
}

// ---------------------------------------------------------------------------
// Process snapshots
// ---------------------------------------------------------------------------

export type ProjectProcesses = Partial<Record<ProcessKind, ProcessSnapshot>>;

const processSignal = createSignal();
let processesByProject: Record<string, ProjectProcesses> = {};

function applySnapshot(snapshot: ProcessSnapshot) {
  const current = processesByProject[snapshot.projectId] ?? {};
  processesByProject = {
    ...processesByProject,
    [snapshot.projectId]: { ...current, [snapshot.kind]: snapshot },
  };
}

const EMPTY_PROCESSES: ProjectProcesses = {};

export function useProjectProcesses(projectId: string | null): ProjectProcesses {
  return useSyncExternalStore(processSignal.subscribe, () =>
    projectId ? (processesByProject[projectId] ?? EMPTY_PROCESSES) : EMPTY_PROCESSES,
  );
}

export function useAllProcesses(): Record<string, ProjectProcesses> {
  return useSyncExternalStore(processSignal.subscribe, () => processesByProject);
}

/** Single status for a project's dot: active work wins over idle, errors over idle. */
export function aggregateStatus(processes: ProjectProcesses | undefined): ProcessStatus {
  if (!processes) return "idle";
  const statuses = PROCESS_KINDS.map((kind) => processes[kind]?.status ?? "idle");
  if (processes.preview?.status === "running") return "running";
  if (statuses.some((s) => s === "starting" || s === "stopping" || s === "running")) return "starting";
  if (statuses.includes("error")) return "error";
  return "idle";
}

// ---------------------------------------------------------------------------
// Logs
// ---------------------------------------------------------------------------

export type ProjectLogs = Record<ProcessKind, LogLine[]>;

const logSignal = createSignal();
let logsByProject: Record<string, ProjectLogs> = {};

const EMPTY_LOGS: ProjectLogs = { preview: [], check: [], render: [] };

function appendLines(lines: LogLine[]) {
  if (lines.length === 0) return;
  const next = { ...logsByProject };
  // Group by project + channel so each array is copied once per batch.
  const touched = new Map<string, LogLine[]>();
  for (const line of lines) {
    const key = `${line.projectId}\u0000${line.kind}`;
    let channel = touched.get(key);
    if (!channel) {
      const project = next[line.projectId] ?? EMPTY_LOGS;
      channel = project[line.kind].slice();
      touched.set(key, channel);
    }
    const last = channel[channel.length - 1];
    if (last && last.transient && last.stream === line.stream) {
      channel[channel.length - 1] = line; // progress redraw
    } else {
      channel.push(line);
    }
  }
  for (const [key, channel] of touched) {
    const [projectId, kind] = key.split("\u0000") as [string, ProcessKind];
    const project = next[projectId] ?? EMPTY_LOGS;
    const capped =
      channel.length > MAX_LINES_PER_CHANNEL
        ? channel.slice(channel.length - MAX_LINES_PER_CHANNEL)
        : channel;
    next[projectId] = { ...project, [kind]: capped };
  }
  logsByProject = next;
  logSignal.notify();
}

export function clearProjectLogs(projectId: string, kind?: ProcessKind) {
  const project = logsByProject[projectId];
  if (!project) return;
  logsByProject = {
    ...logsByProject,
    [projectId]: kind ? { ...project, [kind]: [] } : EMPTY_LOGS,
  };
  logSignal.notify();
}

export function useProjectLogs(projectId: string | null): ProjectLogs {
  return useSyncExternalStore(logSignal.subscribe, () =>
    projectId ? (logsByProject[projectId] ?? EMPTY_LOGS) : EMPTY_LOGS,
  );
}

// ---------------------------------------------------------------------------
// Bridge: subscribe to backend events once, at the app root
// ---------------------------------------------------------------------------

export function useProcessEvents() {
  useEffect(() => {
    let disposed = false;
    const unlisteners: UnlistenFn[] = [];
    const seenKeys = new Set<string>();

    Promise.all([
      onProcessLog(appendLines),
      onProcessStatus((snapshot) => {
        seenKeys.add(`${snapshot.projectId}:${snapshot.kind}`);
        applySnapshot(snapshot);
        processSignal.notify();
      }),
    ])
      .then(async (fns) => {
        if (disposed) {
          fns.forEach((unlisten) => unlisten());
          return;
        }
        unlisteners.push(...fns);
        // Initial state, without overwriting anything an event already delivered.
        const snapshots = await api.listProcesses();
        if (disposed) return;
        for (const snapshot of snapshots) {
          if (!seenKeys.has(`${snapshot.projectId}:${snapshot.kind}`)) applySnapshot(snapshot);
        }
        processSignal.notify();
      })
      .catch((error) => toastError("Could not subscribe to process events", error));

    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, []);
}
