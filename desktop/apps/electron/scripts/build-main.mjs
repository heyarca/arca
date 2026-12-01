// Bundles the Electron main and preload scripts with esbuild.
// main: ESM (the package is type: module); preload: CJS under the .cjs
// extension, as sandboxed preloads require CommonJS.

import { build } from "esbuild";
import { buildScreenSnapshot } from "./build-snapshot.mjs";

buildScreenSnapshot();

const common = {
  bundle: true,
  platform: "node",
  external: ["electron", "electron-updater"],
  logLevel: "warning",
};

await build({
  ...common,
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
