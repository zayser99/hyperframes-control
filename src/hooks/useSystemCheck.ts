// System check state: runs `hyperframes doctor --json` once at startup (about a
// second) and on demand. Shared by the sidebar entry and the System check modal.

import { useCallback, useEffect, useSyncExternalStore } from "react";
import { api, errorMessage } from "../services/tauri";
import type { DoctorCheck, DoctorReport } from "../types";

export type SystemCheckState =
  | { status: "idle" }
  | { status: "running"; previous: DoctorReport | null }
  | { status: "done"; report: DoctorReport }
  /** The CLI itself could not run (no Node.js, no npx…). */
  | { status: "error"; message: string };

let state: SystemCheckState = { status: "idle" };
const listeners = new Set<() => void>();

function setState(next: SystemCheckState) {
  state = next;
  for (const listener of listeners) listener();
}

export async function runSystemCheck(): Promise<void> {
  if (state.status === "running") return;
  setState({ status: "running", previous: state.status === "done" ? state.report : null });
  try {
    setState({ status: "done", report: await api.runDoctor() });
  } catch (error) {
    setState({ status: "error", message: errorMessage(error) });
  }
}

/** Required checks that fail. */
export function problems(report: DoctorReport): DoctorCheck[] {
  return report.checks.filter((check) => !check.ok && !check.optional);
}

/** "ok" | "issues" | "checking" | "unknown", for the sidebar dot. */
export function summary(current: SystemCheckState): "ok" | "issues" | "checking" | "unknown" {
  switch (current.status) {
    case "running":
      return "checking";
    case "error":
      return "issues";
    case "done":
      return current.report.ok && problems(current.report).length === 0 ? "ok" : "issues";
    default:
      return "unknown";
  }
}

export function useSystemCheck(): { state: SystemCheckState; run: () => Promise<void> } {
  const current = useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => state,
  );
  const run = useCallback(() => runSystemCheck(), []);
  return { state: current, run };
}

/** Runs the check once when the app starts. */
export function useStartupSystemCheck(): void {
  useEffect(() => {
    if (state.status === "idle") void runSystemCheck();
  }, []);
}
