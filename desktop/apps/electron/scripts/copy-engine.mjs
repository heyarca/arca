// Electron Builder's default file matcher removes node_modules even from
// extraResources. The upstream executable resolves its native modules here.
import { execFileSync } from "node:child_process";
import fs from "node:fs/promises";
import path from "node:path";

export default async ({ appOutDir, packager, arch }) => {
  const source = process.env.ARCA_ENGINE_DIR || path.join(packager.projectDir, "resources", "engine");
  await fs.access(path.join(source, "t3"), fs.constants.X_OK);
  await fs.access(path.join(source, "binMain.mjs"));
  const expectedPin = "8bbdd3366783449884645243a5b77666cb00844b";
  if ((await fs.readFile(path.join(source, "REVISION"), "utf8")).trim() !== expectedPin) {
    throw new Error("Stage the pinned engine with scripts/build-engine.sh before packaging.");
  }
  if ((await fs.readFile(path.join(source, "ARCA_GIT_CARD"), "utf8")).trim() !== "1") {
    throw new Error("Rebuild the bundled engine for the chat Git card.");
  }
  if ((await fs.readFile(path.join(source, "ARCA_TOOLLESS"), "utf8")).trim() !== "2") {
    throw new Error("Rebuild the bundled engine for subscription-only text turns.");
  }
  if ((await fs.readFile(path.join(source, "ARCA_CODEX_FOLLOW_THROUGH"), "utf8").catch(() => "")).trim() !== "1") {
    throw new Error("Rebuild the bundled engine for Codex chat follow-through.");
  }
  if ((await fs.readFile(path.join(source, "ARCA_UNDO_TURN_START"), "utf8").catch(() => "")).trim() !== "1") {
    throw new Error("Rebuild the bundled engine for turn-start snapshots.");
  }
  if (packager.platform.name !== "mac" || arch !== 3) {
    throw new Error("The bundled engine currently requires a macOS arm64 package.");
  }
  await fs.access(path.join(appOutDir, packager.appInfo.productFilename + ".app", "Contents", "Resources", "whisper", "whisper-cli"), fs.constants.X_OK);
  const resources = path.join(appOutDir, packager.appInfo.productFilename + ".app", "Contents", "Resources");
  await fs.access(path.join(resources, "harnessd", "arca-harnessd"), fs.constants.X_OK);
  await fs.access(path.join(resources, "notch", "arca-notch"), fs.constants.X_OK);
  await fs.access(path.join(resources, "whisper", "talk-decoder"), fs.constants.X_OK);
  execFileSync("/usr/bin/xcrun", ["swiftc", "-O", "-target", "arm64-apple-macos15.0",
    path.join(packager.projectDir, "scripts/talk-voice.swift"), "-o", path.join(resources, "talk-voice")]);
  await fs.copyFile(path.join(packager.projectDir, "dist/electron/screen-snapshot"), path.join(resources, "screen-snapshot"));
  const helper = path.resolve(packager.projectDir, "../talk-model");
  execFileSync("cargo", ["build", "--locked", "--release", "--target-dir", path.join(helper, "target")], { cwd: helper, stdio: "inherit" });
  await fs.copyFile(path.join(helper, "target/release/arca-talk-model"), path.join(resources, "harnessd/arca-talk-model"));
  const destination = path.join(resources, "engine");
  await fs.access(path.join(source, "node_modules", "node-pty", "package.json"));
  // Arca loads its own renderer. The private engine only needs its API and runtime modules.
  await fs.cp(source, destination, {
    recursive: true,
    verbatimSymlinks: true,
    filter: entry => {
      const relative = path.relative(source, entry);
      return relative !== "client" &&
        relative !== "node_modules/playwright-core/types" &&
        relative !== "node_modules/node-pty/third_party/conpty" &&
        !/^(?:node_modules\/).*\/prebuilds\/(?:win32-[^/]+|darwin-x64)$/.test(relative);
    },
  });
  // build-engine stages into mktemp (0700); a DMG is mounted by other users.
  await fs.chmod(destination, 0o755);
};
