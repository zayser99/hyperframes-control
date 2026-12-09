// Screenshot harness for docs/manual: renders the real <App /> against a mocked
// Tauri backend (official @tauri-apps/api/mocks) and puts it in a given state.
//
//   http://localhost:1420/scripts/manual-screenshots/index.html?scene=preview
//
// Log text comes from real CLI runs (fixtures.json, paths anonymized to /Users/demo).
// Run `node scripts/manual-screenshots/capture.mjs` to regenerate every image.

import React from "react";
import ReactDOM from "react-dom/client";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import App from "../../src/App";
import "../../src/index.css";
import type {
  AppSettings,
  CliTestResult,
  DoctorCheck,
  DoctorReport,
  DroppedItem,
  EnvironmentInfo,
  LogLine,
  LogStream,
  OpenTarget,
  OrphanProcess,
  ProcessKind,
  ProcessSnapshot,
  ProjectView,
} from "../../src/types";
import fixtures from "./fixtures.json";

type FixtureLine = { stream: LogStream; text: string };
const FIX = fixtures as Record<"preview" | "check" | "checkFail" | "render" | "renderFail", FixtureLine[]>;

declare global {
  interface Window {
    __screenshotReady?: boolean;
    __screenshotError?: string;
  }
}

// ---------------------------------------------------------------------------
// Demo data
// ---------------------------------------------------------------------------

const DAY = 86_400_000;
const NOW = Date.now();

function project(id: string, port: number | null, lastUsedDaysAgo: number): ProjectView {
  return {
    id,
    name: id,
    path: `/Users/demo/Videos/${id}`,
    preferredPort: port,
    lastUsedAt: NOW - lastUsedDaysAgo * DAY,
    createdAt: NOW - 30 * DAY,
    exists: true,
    looksLikeProject: true,
  };
}

const PROJECTS: ProjectView[] = [
  project("launch-film", null, 0),
  project("product-explainer", null, 1),
  project("brand-teaser", null, 3),
];

const SETTINGS: AppSettings = {
  cliPathOverride: null,
  nodeBinDirOverride: null,
  allowNpxFallback: true,
  openBrowserOnPreview: false,
  closeToTray: true,
  activeProjectId: "launch-film",
};

const CLI = {
  kind: "direct" as const,
  source: "path" as const,
  program: "/Users/demo/Library/pnpm/hyperframes",
  prefixArgs: [],
};

const ENV: EnvironmentInfo = {
  platform: "macos",
  pathSource: "loginShell",
  pathEntries: [
    "/Users/demo/Library/pnpm",
    "/Users/demo/.nvm/versions/node/v24.11.0/bin",
    "/Users/demo/.local/bin",
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
  ],
  nodePath: "/Users/demo/.nvm/versions/node/v24.11.0/bin/node",
  cli: CLI,
  cliError: null,
};

const TEST_RESULT: CliTestResult = {
  ok: true,
  cli: CLI,
  version: "0.10.15",
  nodePath: ENV.nodePath,
  nodeVersion: "24.11.0",
  warnings: [],
  error: null,
  durationMs: 412,
};

function snapshot(projectId: string, kind: ProcessKind, patch: Partial<ProcessSnapshot>): ProcessSnapshot {
  return {
    projectId,
    kind,
    status: "idle",
    pid: null,
    url: null,
    startedAt: null,
    command: null,
    message: null,
    lastOutcome: null,
    progress: null,
    stage: null,
    outputPath: null,
    ...patch,
  };
}

const PREVIEW_CMD = "hyperframes preview --foreground --no-open --port 3002";
const RENDER_OUT = "/Users/demo/Videos/launch-film/renders/launch-film_2026-12-06_10-24-31.mp4";
const RENDER_CMD = `hyperframes render --quality draft --format mp4 --output ${RENDER_OUT}`;

const previewRunning = snapshot("launch-film", "preview", {
  status: "running",
  pid: 48213,
  url: "http://localhost:3002/#project/launch-film",
  startedAt: NOW - 14 * 60_000,
  command: PREVIEW_CMD,
});

// ---------------------------------------------------------------------------
// Logs
// ---------------------------------------------------------------------------

let seq = 0;
let clock = new Date(NOW).setHours(10, 21, 4, 0); // a fixed mid-morning session

function block(projectId: string, kind: ProcessKind, command: string, lines: FixtureLine[], footer?: string): LogLine[] {
  const make = (stream: LogStream, text: string): LogLine => {
    clock += 40 + (seq % 7) * 30;
    return { seq: seq++, projectId, kind, stream, text, ts: clock, transient: false };
  };
  return [
    make("system", `$ ${command}`),
    ...lines.map((l) => make(l.stream, l.text)),
    ...(footer ? [make("system", footer)] : []),
  ];
}

/** Preview output while the server is still up (drop the shutdown lines). */
const PREVIEW_LIVE = FIX.preview.slice(0, FIX.preview.findIndex((l) => l.text.includes("Press Ctrl+C")) + 1);
const RENDER_AT_47 = FIX.render.slice(0, FIX.render.findIndex((l) => l.text.includes("Capturing frame 145/300")) + 1);

// ---------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// System check, Open with, drag & drop
// ---------------------------------------------------------------------------

function check(name: string, ok: boolean, detail: string, extra: Partial<DoctorCheck> = {}): DoctorCheck {
  return { name, ok, detail, hint: null, optional: false, ...extra };
}

const CHROME_PENDING = check(
  "Chrome",
  true,
  "Not downloaded yet: render downloads chrome-headless-shell 158.0.8127.107 first.",
  { hint: "Run: npx hyperframes browser ensure" },
);

const DOCTOR_COMMON: DoctorCheck[] = [
  check("Version", true, "0.10.25 (latest)", { optional: true }),
  check("CLI binary", true, "npx / bunx (temporary cache)"),
  check("CPU", true, "10 cores · Apple M4 @ 2400MHz"),
  check("Memory", true, "16.0 GB total · 6.0 GB available"),
  check("Disk", true, "50.0 GB free"),
  check("Archive extractor", true, "unzip"),
  check("whisper-cpp", false, "Not found (optional — needed for transcription)", {
    hint: "brew install whisper-cpp",
    optional: true,
  }),
  check("TTS (Kokoro)", false, "Not installed (optional — local voice fallback)", {
    hint: "pip install kokoro-onnx soundfile",
    optional: true,
  }),
  check("Docker", false, "Not found", { hint: "https://docs.docker.com/get-docker/", optional: true }),
];

const DOCTOR_OK: DoctorReport = {
  ok: true,
  platform: "darwin",
  arch: "arm64",
  durationMs: 940,
  checks: [
    check("Node.js", true, "v24.11.0 (darwin arm64)"),
    check("FFmpeg", true, "ffmpeg 8.0.1 at /opt/homebrew/bin/ffmpeg"),
    check("FFprobe", true, "ffprobe 8.0.1 at /opt/homebrew/bin/ffprobe"),
    CHROME_PENDING,
    ...DOCTOR_COMMON,
  ],
};

const DOCTOR_ISSUES: DoctorReport = {
  ...DOCTOR_OK,
  ok: false,
  checks: [
    check("Node.js", true, "v24.11.0 (darwin arm64)"),
    check("FFmpeg", false, "Not found", { hint: "brew install ffmpeg" }),
    check("FFprobe", false, "Not found", { hint: "brew install ffmpeg" }),
    CHROME_PENDING,
    ...DOCTOR_COMMON,
  ],
};

const OPEN_TARGETS: OpenTarget[] = [
  { id: "files", label: "Finder", kind: "files" },
  { id: "vscode", label: "VS Code", kind: "editor" },
  { id: "cursor", label: "Cursor", kind: "editor" },
  { id: "terminal", label: "Terminal", kind: "terminal" },
  { id: "claude", label: "Claude Code", kind: "agent" },
];

const DROPPED: Record<string, DroppedItem> = {
  "/Users/demo/Movies/interview.mp4": {
    path: "/Users/demo/Movies/interview.mp4",
    name: "interview.mp4",
    parent: "/Users/demo/Movies",
    kind: "video",
  },
  "/Users/demo/Videos/teaser": {
    path: "/Users/demo/Videos/teaser",
    name: "teaser",
    parent: "/Users/demo/Videos",
    kind: "emptyFolder",
  },
};

function dragEvent(type: "enter" | "drop", path: string) {
  return emit(`tauri://drag-${type}`, { paths: [path], position: { x: 600, y: 390 } });
}

interface Scene {
  projects: ProjectView[];
  activeProjectId: string | null;
  processes: ProcessSnapshot[];
  logs: () => LogLine[];
  orphans: OrphanProcess[];
  /** When set, `create_project` fails with this backend error. */
  createError?: string;
  /** `create_project` never finishes and reports this progress line. */
  createProgress?: string;
  /** `run_doctor` result (default: everything installed). */
  doctor?: DoctorReport;
  /** Fresh install: the System check opens by itself. */
  firstLaunch?: boolean;
  /** UI steps after the first render (clicks, typing). */
  act?: () => Promise<void>;
}

const base: Scene = {
  projects: PROJECTS,
  activeProjectId: "launch-film",
  processes: [],
  logs: () => [],
  orphans: [],
};

const ORPHANS: OrphanProcess[] = [
  {
    pid: 82867,
    startTime: Math.floor(NOW / 1000) - 26 * 60,
    role: "preview",
    subcommand: "preview",
    command:
      "/Users/demo/.nvm/versions/node/v24.11.0/bin/node /Users/demo/.npm/_npx/110f701c48e68d66/node_modules/.bin/hyperframes preview --port 3005 --foreground --no-open --force-new",
    cwd: "/Users/demo/Videos/product-explainer",
    port: 3005,
    url: "http://localhost:3005/#project/product-explainer",
    projectId: "product-explainer",
    processCount: 2,
    memoryBytes: 236_617_728,
    autoExits: false,
  },
  {
    pid: 82764,
    startTime: Math.floor(NOW / 1000) - 2 * 60,
    role: "warmCheck",
    subcommand: "check",
    command:
      "/Users/demo/.nvm/versions/node/v24.11.0/bin/node /Users/demo/.npm/_npx/110f701c48e68d66/node_modules/hyperframes/dist/warmCheck.js 300000",
    cwd: "/Users/demo/Videos/launch-film",
    port: null,
    url: null,
    projectId: "launch-film",
    processCount: 6,
    memoryBytes: 441_778_176,
    autoExits: true,
  },
];

const SCENES: Record<string, Scene> = {
  welcome: { ...base, projects: [], activeProjectId: null },

  project: base,

  preview: {
    ...base,
    processes: [previewRunning],
    logs: () => block("launch-film", "preview", PREVIEW_CMD, PREVIEW_LIVE),
  },

  "check-passed": {
    ...base,
    processes: [
      previewRunning,
      snapshot("launch-film", "check", {
        lastOutcome: { result: "success", exitCode: 0, finishedAt: NOW - 20_000, durationMs: 2540, outputPath: null },
      }),
    ],
    logs: () => [
      ...block("launch-film", "preview", PREVIEW_CMD, PREVIEW_LIVE),
      ...block("launch-film", "check", "hyperframes check", FIX.check, "✓ Finished: exit code 0 after 2.5s"),
    ],
    act: () => clickTab("Check"),
  },

  "check-failed": {
    ...base,
    activeProjectId: "product-explainer",
    processes: [
      snapshot("product-explainer", "check", {
        lastOutcome: { result: "failure", exitCode: 1, finishedAt: NOW - 15_000, durationMs: 3120, outputPath: null },
      }),
    ],
    logs: () =>
      block("product-explainer", "check", "hyperframes check", FIX.checkFail, "✗ Failed: exit code 1 after 3.1s"),
    act: () => clickTab("Check"),
  },

  "render-progress": {
    ...base,
    processes: [
      previewRunning,
      snapshot("launch-film", "render", {
        status: "running",
        pid: 51877,
        startedAt: NOW - 2_000,
        command: RENDER_CMD,
        progress: 47,
        stage: "Capture 145/300",
        outputPath: RENDER_OUT,
      }),
    ],
    logs: () => [
      ...block("launch-film", "preview", PREVIEW_CMD, PREVIEW_LIVE),
      ...block("launch-film", "render", RENDER_CMD, RENDER_AT_47),
    ],
    act: async () => {
      setRenderPrefs("draft", "mp4");
      await clickTab("Render");
    },
  },

  "render-done": {
    ...base,
    processes: [
      previewRunning,
      snapshot("launch-film", "render", {
        lastOutcome: { result: "success", exitCode: 0, finishedAt: NOW - 8_000, durationMs: 6210, outputPath: RENDER_OUT },
      }),
    ],
    logs: () => [
      ...block("launch-film", "preview", PREVIEW_CMD, PREVIEW_LIVE),
      ...block("launch-film", "render", RENDER_CMD, FIX.render, "✓ Finished: exit code 0 after 6.2s"),
    ],
    act: async () => {
      setRenderPrefs("draft", "mp4");
      await clickTab("Render");
    },
  },

  "render-error": {
    ...base,
    activeProjectId: "brand-teaser",
    processes: [
      snapshot("brand-teaser", "render", {
        status: "error",
        message: "exit code 1: ✗  Render failed",
        lastOutcome: { result: "failure", exitCode: 1, finishedAt: NOW - 30_000, durationMs: 46_120, outputPath: null },
      }),
    ],
    logs: () =>
      block(
        "brand-teaser",
        "render",
        "hyperframes render --quality looks --format mp4 --output /Users/demo/Videos/brand-teaser/renders/brand-teaser_2026-12-06_11-02-17.mp4",
        FIX.renderFail,
        "✗ Failed: exit code 1 after 46.1s",
      ),
    act: () => clickTab("Errors"),
  },

  "log-search": {
    ...base,
    processes: [
      previewRunning,
      snapshot("launch-film", "render", {
        lastOutcome: { result: "success", exitCode: 0, finishedAt: NOW - 8_000, durationMs: 6210, outputPath: RENDER_OUT },
      }),
    ],
    logs: () => [
      ...block("launch-film", "preview", PREVIEW_CMD, PREVIEW_LIVE),
      ...block("launch-film", "render", RENDER_CMD, FIX.render, "✓ Finished: exit code 0 after 6.2s"),
    ],
    act: () => typeInto('input[placeholder="Search logs"]', "frame"),
  },

  orphans: {
    ...base,
    processes: [previewRunning],
    logs: () => block("launch-film", "preview", PREVIEW_CMD, PREVIEW_LIVE),
    orphans: ORPHANS,
    act: () => clickButton("Orphan processes"),
  },

  "orphans-badge": {
    ...base,
    processes: [previewRunning],
    logs: () => block("launch-film", "preview", PREVIEW_CMD, PREVIEW_LIVE),
    orphans: ORPHANS,
  },

  "new-project": {
    ...base,
    act: () => fillNewProject("summer-launch", "Portrait", "warm-grain"),
  },

  "new-project-error": {
    ...base,
    // Real CLI output for an example that is not in the registry.
    createError:
      'hyperframes init failed (exit code 1): Failed to scaffold example "warm-grian": Item "warm-grian" not found in registry. Available: decision-tree, kinetic-type, nyt-graph, play-mode, product-promo, swiss-grid, vignelli, warm-grain Use --example blank for offline use.',
    act: async () => {
      await fillNewProject("summer-launch", "Portrait", "__custom", "warm-grian");
      await clickButton("Create project");
    },
  },

  "system-check": {
    ...base,
    projects: [],
    activeProjectId: null,
    firstLaunch: true,
  },

  "system-check-issues": {
    ...base,
    doctor: DOCTOR_ISSUES,
    act: async () => {
      await sleep(200);
      await clickButton("System check");
    },
  },

  "open-with": {
    ...base,
    act: async () => {
      (await waitFor(() => document.querySelector<HTMLButtonElement>('button[title="Open with…"]'))).click();
    },
  },

  "drop-video": {
    ...base,
    act: () => dragEvent("enter", "/Users/demo/Movies/interview.mp4"),
  },

  "new-project-video": {
    ...base,
    act: async () => {
      await dragEvent("drop", "/Users/demo/Movies/interview.mp4");
      await waitFor(() => findButton("Create project"));
      await sleep(100);
      await clickText("Transcribe the speech");
      const language = await waitFor(() => document.querySelector<HTMLSelectElement>("form label select"));
      setSelect(language, "es");
      await sleep(50);
      const body = document.querySelector<HTMLElement>("form .overflow-y-auto");
      if (body) body.scrollTop = body.scrollHeight;
    },
  },

  "new-project-progress": {
    ...base,
    createProgress: "Transcribing...",
    act: async () => {
      await dragEvent("drop", "/Users/demo/Movies/interview.mp4");
      await waitFor(() => findButton("Create project"));
      await sleep(100);
      await clickText("Transcribe the speech");
      await clickButton("Create project");
    },
  },

  "new-project-folder": {
    ...base,
    act: async () => {
      await dragEvent("drop", "/Users/demo/Videos/teaser");
      await waitFor(() => findButton("Create project"));
    },
  },

  settings: {
    ...base,
    act: async () => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: ",", metaKey: true }));
      await waitFor(() => findButton("Test CLI"));
      await sleep(200);
      await clickButton("Test CLI");
      // Scroll the modal body so the Test CLI result card is fully visible.
      const card = await waitFor(() =>
        Array.from(document.querySelectorAll("span, p, div")).find((el) => el.textContent === "HyperFrames 0.10.15"),
      );
      let scroller: HTMLElement | null = card.parentElement;
      while (scroller && scroller.scrollHeight <= scroller.clientHeight) scroller = scroller.parentElement;
      if (scroller) scroller.scrollTop = scroller.scrollHeight;
    },
  },
};

// ---------------------------------------------------------------------------
// UI helpers
// ---------------------------------------------------------------------------

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitFor<T>(probe: () => T | null | undefined, timeoutMs = 5000): Promise<T> {
  const start = Date.now();
  for (;;) {
    const value = probe();
    if (value) return value;
    if (Date.now() - start > timeoutMs) throw new Error("timed out waiting for the UI");
    await sleep(50);
  }
}

function findButton(label: string): HTMLButtonElement | null {
  return (
    Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.trim().startsWith(label)) ?? null
  );
}

async function clickButton(label: string) {
  (await waitFor(() => findButton(label))).click();
}

/** Log console tabs render as "<Label><count>", e.g. "Check55". */
async function clickTab(label: string) {
  const tab = await waitFor(() =>
    Array.from(document.querySelectorAll("button")).find((b) =>
      new RegExp(`^${label}\\d*$`).test(b.textContent?.trim() ?? ""),
    ),
  );
  tab.click();
}

async function typeInto(selector: string, text: string) {
  const input = await waitFor(() => document.querySelector<HTMLInputElement>(selector));
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  setter?.call(input, text);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

async function fillNewProject(name: string, shape: string, example: string, customExample?: string) {
  (await waitFor(() => document.querySelector<HTMLButtonElement>('button[title="New project"]'))).click();
  await typeInto('input[placeholder="my-video"]', name);
  await clickButton(shape);
  const select = await waitFor(() => document.querySelector<HTMLSelectElement>("form select"));
  Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set?.call(select, example);
  select.dispatchEvent(new Event("change", { bubbles: true }));
  if (customExample) {
    await sleep(50);
    await typeInto('input[placeholder="example-name"]', customExample);
  }
  await sleep(100);
}

function clickText(text: string) {
  const el = Array.from(document.querySelectorAll<HTMLElement>("label span, button span, span")).find(
    (node) => node.textContent === text,
  );
  if (!el) throw new Error(`no element with text "${text}"`);
  el.click();
  return sleep(80);
}

function setSelect(select: HTMLSelectElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set?.call(select, value);
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

function setRenderPrefs(quality: string, format: string) {
  window.localStorage.setItem("hfc.renderOptions", JSON.stringify({ quality, format }));
}

// ---------------------------------------------------------------------------
// Boot
// ---------------------------------------------------------------------------

const sceneName = new URLSearchParams(location.search).get("scene") ?? "project";
const scene = SCENES[sceneName];
if (!scene) throw new Error(`unknown scene "${sceneName}"; known: ${Object.keys(SCENES).join(", ")}`);

// Render prefs are read on mount, so they must be in place before the first render.
window.localStorage.removeItem("hfc.renderOptions");
window.localStorage.removeItem("hfc.newProject");
window.localStorage.removeItem("hfc.openWith");
if (scene.firstLaunch) window.localStorage.removeItem("hfc.systemCheckSeen");
else window.localStorage.setItem("hfc.systemCheckSeen", "1");
if (["render-progress", "render-done", "log-search"].includes(sceneName)) setRenderPrefs("draft", "mp4");

let settings: AppSettings = { ...SETTINGS, activeProjectId: scene.activeProjectId };

mockIPC(
  (cmd, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    switch (cmd) {
      case "get_settings":
        return settings;
      case "update_settings":
        settings = args.settings as AppSettings;
        return settings;
      case "set_active_project":
        settings = { ...settings, activeProjectId: (args.id as string | null) ?? null };
        return null;
      case "list_projects":
        return scene.projects;
      case "touch_project":
      case "rename_project":
      case "set_project_port":
        return scene.projects.find((p) => p.id === args.id) ?? null;
      case "list_processes":
        return scene.processes;
      case "scan_orphans":
        return scene.orphans;
      case "get_environment_info":
        return ENV;
      case "test_cli":
        return TEST_RESULT;
      case "create_project":
        if (scene.createProgress) {
          const line = scene.createProgress;
          setTimeout(() => void emit("create-project-progress", line), 150);
          return new Promise(() => {}); // still running
        }
        return Promise.reject({ kind: "process", message: scene.createError ?? "not available in screenshots" });
      case "run_doctor":
        return scene.doctor ?? DOCTOR_OK;
      case "list_open_targets":
        return OPEN_TARGETS;
      case "inspect_paths":
        return (args.paths as string[]).map(
          (path) => DROPPED[path] ?? { path, name: path.split("/").pop() ?? path, parent: null, kind: "other" },
        );
      default:
        return null; // dialogs, opener, start/stop: no-ops in screenshots
    }
  },
  { shouldMockEvents: true },
);
mockWindows("main"); // getCurrentWebview() (drag & drop) needs window metadata

async function run() {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
  await sleep(400); // listeners registered, initial invokes resolved
  const lines = scene.logs();
  for (let i = 0; i < lines.length; i += 200) await emit("process-log", lines.slice(i, i + 200));
  await sleep(150);
  await scene.act?.();
  await sleep(500); // let the last render and transitions settle
  window.__screenshotReady = true;
}

run().catch((error: unknown) => {
  window.__screenshotError = String(error);
  console.error(error);
});
