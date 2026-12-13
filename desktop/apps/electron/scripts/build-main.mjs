// Bundles the Electron main and preload scripts with esbuild.
// main: ESM (the package is type: module); preload: CJS under the .cjs
// extension, as sandboxed preloads require CommonJS.

import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { build } from "esbuild";
import { buildScreenSnapshot } from "./build-snapshot.mjs";

buildScreenSnapshot();
const commit = execFileSync("git", ["rev-parse", "HEAD"], { encoding: "utf8" }).trim();

const common = {
  bundle: true,
  platform: "node",
  external: ["electron", "electron-updater"],
  logLevel: "warning",
};

await build({
  ...common,
  define: {
    __ARCA_BUILD_SHA__: JSON.stringify(commit.slice(0, 8)),
    __ARCA_BUILD_DATE__: JSON.stringify(new Date().toISOString().slice(0, 10)),
  },
  entryPoints: [{ in: "src/main.ts", out: "main" }],
  outdir: "dist/electron",
  format: "esm",
});

await build({
  ...common,
  entryPoints: [{ in: "src/preload.ts", out: "preload" }],
  outdir: "dist/electron",
  format: "cjs",
  outExtension: { ".js": ".cjs" },
});

// Sealed by the app signature and readable without running Electron.
writeFileSync("dist/electron/release-build.json", `${JSON.stringify({ commit })}\n`);
