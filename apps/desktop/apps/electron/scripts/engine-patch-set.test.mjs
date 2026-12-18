import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import copyEngine from "./copy-engine.mjs";

const scripts = path.dirname(fileURLToPath(import.meta.url));
const projectDir = path.dirname(scripts);
const cli = path.join(scripts, "engine-patch-set.mjs");

async function fixture(t) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "arca-engine-test-"));
  t.after(() => fs.rm(dir, { recursive: true, force: true }));
  for (const [name, value] of Object.entries({
    t3: "binary", "binMain.mjs": "entry", REVISION: "8bbdd3366783449884645243a5b77666cb00844b",
    ARCA_GIT_CARD: "1", ARCA_TOOLLESS: "2", ARCA_CODEX_FOLLOW_THROUGH: "1", ARCA_UNDO_TURN_START: "1",
  })) await fs.writeFile(path.join(dir, name), value);
  await fs.chmod(path.join(dir, "t3"), 0o755);
  return dir;
}

function check(dir) {
  try { execFileSync(process.execPath, [cli, "check", dir], { stdio: "ignore" }); return true; }
  catch { return false; }
}

test("old staged engine cannot be packaged or reused", async t => {
  const dir = await fixture(t);
  const previous = process.env.ARCA_ENGINE_DIR;
  process.env.ARCA_ENGINE_DIR = dir;
  t.after(() => { if (previous === undefined) delete process.env.ARCA_ENGINE_DIR; else process.env.ARCA_ENGINE_DIR = previous; });
  await assert.rejects(copyEngine({ appOutDir: dir, packager: { projectDir, platform: { name: "other" } }, arch: 0 }), /patch set/i);
  assert.equal(check(dir), false);
});

test("fingerprint changes when a patch changes", async t => {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "arca-patches-test-"));
  t.after(() => fs.rm(dir, { recursive: true, force: true }));
  for (const name of await fs.readdir(scripts)) {
    if (name === "engine-patch-set.mjs" || name.endsWith(".patch")) {
      await fs.copyFile(path.join(scripts, name), path.join(dir, name));
    }
  }
  const copiedCli = path.join(dir, "engine-patch-set.mjs");
  const get = () => execFileSync(process.execPath, [copiedCli, "fingerprint"], { encoding: "utf8" });
  const before = get();
  await fs.appendFile(path.join(dir, "engine-subscription-recognition.patch"), "\n");
  assert.notEqual(get(), before);
});

test("reuse requires the current fingerprint and every marker", async t => {
  const dir = await fixture(t);
  const fingerprint = execFileSync(process.execPath, [cli, "fingerprint"], { encoding: "utf8" });
  await fs.writeFile(path.join(dir, "ARCA_PATCH_SET"), fingerprint);
  assert.equal(check(dir), true);
  await fs.writeFile(path.join(dir, "ARCA_PATCH_SET"), "different\n");
  assert.equal(check(dir), false);
  await fs.writeFile(path.join(dir, "ARCA_PATCH_SET"), fingerprint);
  await fs.rm(path.join(dir, "ARCA_UNDO_TURN_START"));
  assert.equal(check(dir), false);
});
