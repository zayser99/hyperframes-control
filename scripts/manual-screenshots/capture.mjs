#!/usr/bin/env node
// Regenerates the screenshots in docs/manual/images/.
//
//   node scripts/manual-screenshots/capture.mjs            # every scene
//   node scripts/manual-screenshots/capture.mjs preview    # only some scenes
//
// Starts the Vite dev server if it is not running, drives a headless Chrome over
// the DevTools protocol (Node's built-in WebSocket, no extra dependencies) and
// saves 1200×780 @2x PNGs, the app window's default size.
// Chrome: $CHROME_PATH, else the copy HyperFrames caches, else Google Chrome.

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const OUT_DIR = join(ROOT, "docs/manual/images");
const DEV_URL = "http://localhost:1420";
const HARNESS = `${DEV_URL}/scripts/manual-screenshots/index.html`;
const VIEWPORT = { width: 1200, height: 780, deviceScaleFactor: 2, mobile: false };
const DEBUG_PORT = 9333;

const SCENES = [
  "welcome",
  "project",
  "preview",
  "check-passed",
  "check-failed",
  "render-progress",
  "render-done",
  "render-error",
  "log-search",
  "orphans-badge",
  "orphans",
  "settings",
  "new-project",
  "new-project-error",
  "new-project-video",
  "new-project-progress",
  "new-project-folder",
  "drop-video",
  "open-with",
  "system-check",
  "system-check-issues",
];

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function findChrome() {
  if (process.env.CHROME_PATH) return process.env.CHROME_PATH;
  const cache = join(homedir(), ".cache/hyperframes/chrome/chrome-headless-shell");
  if (existsSync(cache)) {
    for (const version of readdirSync(cache).sort().reverse()) {
      for (const sub of readdirSync(join(cache, version))) {
        const bin = join(cache, version, sub, "chrome-headless-shell");
        if (existsSync(bin)) return bin;
      }
    }
  }
  const mac = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
  if (existsSync(mac)) return mac;
  throw new Error("No Chrome found: set CHROME_PATH");
}

async function isUp(url) {
  try {
    return (await fetch(url)).ok;
  } catch {
    return false;
  }
}

async function waitUntil(probe, timeoutMs, what) {
  const start = Date.now();
  while (!(await probe())) {
    if (Date.now() - start > timeoutMs) throw new Error(`timed out waiting for ${what}`);
    await sleep(200);
  }
}

/** Minimal CDP client over one WebSocket. */
async function connect(wsUrl) {
  const ws = new WebSocket(wsUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = () => rej(new Error(`cannot connect to ${wsUrl}`));
  });
  let id = 0;
  const pending = new Map();
  ws.onmessage = (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      const { resolve: ok, reject: fail } = pending.get(msg.id);
      pending.delete(msg.id);
      msg.error ? fail(new Error(msg.error.message)) : ok(msg.result);
    }
  };
  return {
    send(method, params = {}) {
      const msgId = ++id;
      ws.send(JSON.stringify({ id: msgId, method, params }));
      return new Promise((ok, fail) => pending.set(msgId, { resolve: ok, reject: fail }));
    },
    close: () => ws.close(),
  };
}

async function capture(scene) {
  const target = await (await fetch(`http://127.0.0.1:${DEBUG_PORT}/json/new?about:blank`, { method: "PUT" })).json();
  const page = await connect(target.webSocketDebuggerUrl);
  try {
    await page.send("Emulation.setDeviceMetricsOverride", VIEWPORT);
    await page.send("Page.enable");
    await page.send("Page.navigate", { url: `${HARNESS}?scene=${scene}` });
    await waitUntil(
      async () => {
        const { result } = await page.send("Runtime.evaluate", {
          expression: "window.__screenshotError ? 'error:' + window.__screenshotError : window.__screenshotReady === true",
          returnByValue: true,
        });
        if (typeof result.value === "string") throw new Error(`${scene}: ${result.value}`);
        return result.value === true;
      },
      20_000,
      `scene ${scene}`,
    );
    const { data } = await page.send("Page.captureScreenshot", { format: "png" });
    const file = join(OUT_DIR, `${scene}.png`);
    writeFileSync(file, Buffer.from(data, "base64"));
    console.log(`✓ ${scene} → ${file.replace(ROOT + "/", "")}`);
  } finally {
    page.close();
    await fetch(`http://127.0.0.1:${DEBUG_PORT}/json/close/${target.id}`).catch(() => {});
  }
}

async function main() {
  const wanted = process.argv.slice(2);
  const scenes = wanted.length ? SCENES.filter((s) => wanted.includes(s)) : SCENES;
  if (scenes.length === 0) throw new Error(`unknown scene(s); known: ${SCENES.join(", ")}`);
  mkdirSync(OUT_DIR, { recursive: true });

  let vite;
  if (!(await isUp(DEV_URL))) {
    vite = spawn("pnpm", ["dev"], { cwd: ROOT, stdio: "ignore", detached: true });
    await waitUntil(() => isUp(DEV_URL), 30_000, "the Vite dev server");
  }

  const profile = mkdtempSync(join(tmpdir(), "hfc-shots-"));
  const chrome = spawn(
    findChrome(),
    [
      "--headless",
      `--remote-debugging-port=${DEBUG_PORT}`,
      `--user-data-dir=${profile}`,
      "--hide-scrollbars",
      "--force-color-profile=srgb",
      "--lang=en-US",
      "about:blank",
    ],
    { stdio: "ignore" },
  );

  try {
    await waitUntil(() => isUp(`http://127.0.0.1:${DEBUG_PORT}/json/version`), 15_000, "Chrome");
    for (const scene of scenes) await capture(scene);
  } finally {
    chrome.kill();
    if (vite) process.kill(-vite.pid, "SIGTERM");
    await sleep(300);
    rmSync(profile, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(`✗ ${error.message}`);
  process.exit(1);
});
