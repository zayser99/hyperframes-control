// Orphan (unmanaged) hyperframes processes: periodic scan + kill actions.

import { useCallback, useEffect, useRef, useState } from "react";
import { api, confirmDialog } from "../services/tauri";
import type { OrphanKillReport, OrphanProcess } from "../types";
import { pushToast, toastError } from "./useToasts";

/** Poll fast while the panel is open; slowly in the background for the badge. */
const POLL_OPEN_MS = 10_000;
const POLL_CLOSED_MS = 30_000;

export interface UseOrphans {
  orphans: OrphanProcess[];
  /** Orphans that will not exit by themselves (what the badge counts). */
  activeCount: number;
  scanning: boolean;
  lastScanAt: number | null;
  killingPids: ReadonlySet<number>;
  scan: () => Promise<void>;
  kill: (orphan: OrphanProcess) => Promise<void>;
  killAll: () => Promise<void>;
}

function reportToast(report: OrphanKillReport) {
  if (report.failed.length === 0) {
    pushToast("success", `Killed ${report.killed.length} process tree${report.killed.length === 1 ? "" : "s"}`);
  } else {
    pushToast(
      "error",
      `Killed ${report.killed.length}, failed ${report.failed.length}`,
      report.failed.map((f) => `PID ${f.pid}: ${f.reason}`).join("\n"),
    );
  }
}

export function useOrphans(panelOpen: boolean): UseOrphans {
  const [orphans, setOrphans] = useState<OrphanProcess[]>([]);
  const [scanning, setScanning] = useState(false);
  const [lastScanAt, setLastScanAt] = useState<number | null>(null);
  const [killingPids, setKillingPids] = useState<ReadonlySet<number>>(new Set());
  const inFlight = useRef(false);

  const runScan = useCallback(async (silent: boolean) => {
    if (inFlight.current) return;
    inFlight.current = true;
    if (!silent) setScanning(true);
    try {
      setOrphans(await api.scanOrphans());
      setLastScanAt(Date.now());
    } catch (error) {
      if (!silent) toastError("Could not scan processes", error);
    } finally {
      inFlight.current = false;
      if (!silent) setScanning(false);
    }
  }, []);

  useEffect(() => {
    void runScan(!panelOpen);
    const id = window.setInterval(() => void runScan(true), panelOpen ? POLL_OPEN_MS : POLL_CLOSED_MS);
    return () => window.clearInterval(id);
  }, [panelOpen, runScan]);

  const setKilling = (pids: number[], on: boolean) =>
    setKillingPids((current) => {
      const next = new Set(current);
      pids.forEach((pid) => (on ? next.add(pid) : next.delete(pid)));
      return next;
    });

  const kill = useCallback(
    async (orphan: OrphanProcess) => {
      setKilling([orphan.pid], true);
      try {
        reportToast(await api.killOrphans([{ pid: orphan.pid, startTime: orphan.startTime }]));
      } catch (error) {
        toastError("Could not kill process", error);
      } finally {
        setKilling([orphan.pid], false);
        await runScan(true);
      }
    },
    [runScan],
  );

  const killAll = useCallback(async () => {
    if (orphans.length === 0) return;
    const confirmed = await confirmDialog(
      `Kill ${orphans.length} orphan process tree${orphans.length === 1 ? "" : "s"}?\n\nAny unsaved work in those processes is lost.`,
      "Kill all orphans",
      "Kill All",
    );
    if (!confirmed) return;
    const pids = orphans.map((o) => o.pid);
    setKilling(pids, true);
    try {
      reportToast(await api.killAllOrphans());
    } catch (error) {
      toastError("Could not kill orphans", error);
    } finally {
      setKilling(pids, false);
      await runScan(true);
    }
  }, [orphans, runScan]);

  return {
    orphans,
    activeCount: orphans.filter((o) => !o.autoExits).length,
    scanning,
    lastScanAt,
    killingPids,
    scan: () => runScan(false),
    kill,
    killAll,
  };
}
