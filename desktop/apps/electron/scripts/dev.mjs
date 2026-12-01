// Dev workflow: Vite dev server (renderer, HMR) + esbuild watch (main and
// preload) + Electron. A main-process rebuild restarts Electron; renderer
// changes hot-reload in place.

import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { context as esbuildContext } from "esbuild";
import { createServer } from "vite";
import { buildScreenSnapshot } from "./build-snapshot.mjs";

buildScreenSnapshot();

const require = createRequire(import.meta.url);
// The electron package resolves to the Electron binary path in a Node context.
const electronBinary = require("electron");

let electron = null;
let shuttingDown = false;
let electronExitCode = 0;

function startElectron(devServerUrl) {
  electron = spawn(electronBinary, ["."], {
    stdio: "inherit",
    env: { ...process.env, VITE_DEV_SERVER_URL: devServerUrl },
  });
  electron.on("exit", (code) => {
    if (shuttingDown) return;
    electronExitCode = code ?? 0;
    void shutdown().then(() => process.exit(electronExitCode));
  });
}

let restartTimer = null;
function scheduleRestart() {
  if (shuttingDown) return;
  clearTimeout(restartTimer);
  restartTimer = setTimeout(() => {
    console.log("[dev] main process changed; restarting Electron");
    electron?.kill("SIGTERM");
  }, 150);
}

async function shutdown() {
  if (shuttingDown) return;
  shuttingDown = true;
  clearTimeout(restartTimer);
  electron?.kill("SIGTERM");
}

process.on("SIGINT", () => {
  void shutdown();
});
process.on("SIGTERM", () => {
  void shutdown();
});

const vite = await createServer();
await vite.listen();
const port = vite.config.server?.port ?? 1421;
const devServerUrl = `http://127.0.0.1:${port}/`;
console.log(`[dev] vite renderer on ${devServerUrl}`);

// Main and preload need different output formats, so they watch separately.
const mainBuild = await esbuildContext({
  bundle: true,
  platform: "node",
  external: ["electron", "electron-updater"],
  sourcemap: true,
  logLevel: "warning",
  entryPoints: [{ in: "src/main.ts", out: "main" }],
  outdir: "dist/electron",
  format: "esm",
});
const preloadBuild = await esbuildContext({
  bundle: true,
  platform: "node",
  external: ["electron"],
  sourcemap: true,
  logLevel: "warning",
  entryPoints: [{ in: "src/preload.ts", out: "preload" }],
  outdir: "dist/electron",
  format: "cjs",
  outExtension: { ".js": ".cjs" },
});
await mainBuild.watch(() => scheduleRestart());
await preloadBuild.watch(() => scheduleRestart());

// When Electron quits for good, take the dev servers down with it.
const waitIdle = setInterval(() => {
  if (!shuttingDown) return;
  clearInterval(waitIdle);
  void Promise.all([mainBuild.dispose(), preloadBuild.dispose(), vite.close()]).then(() => {
    process.exit(electronExitCode);
  });
}, 100);

startElectron(devServerUrl);
