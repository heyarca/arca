import { spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const desktop = fileURLToPath(new URL("../", import.meta.url));
const checker = fileURLToPath(new URL("check-release.mjs", import.meta.url));
const src = join(desktop, "apps/desktop/src-tauri");
const copied = mkdtempSync(join(desktop, "target/release-leak-"));

function requireFinding(args, expected) {
  const result = spawnSync(process.execPath, [checker, ...args], { encoding: "utf8" });
  if (result.error) throw result.error;
  if (result.status !== 1 || !expected.test(result.stderr.trim())) {
    throw new Error(`Expected ${expected}, received status ${result.status}: ${result.stderr.trim()}`);
  }
  console.log(`Rejected intentional leak: ${result.stderr.trim()}`);
}

try {
  const names = readdirSync(src);
  for (const name of names.filter((name) => /^tauri\..*\.json5?$/.test(name) || /^Tauri(\..*)?\.toml$/.test(name))) {
    cpSync(join(src, name), join(copied, name));
  }
  cpSync(join(src, "capabilities"), join(copied, "capabilities"), { recursive: true });
  const capability = join(copied, "capabilities/main.json");
  const main = JSON.parse(readFileSync(capability, "utf8"));
  main.permissions.push("wdio:default");
  writeFileSync(capability, JSON.stringify(main));

  requireFinding(["--config-dir", copied], /^permission: wdio:default is granted by main$/);
  requireFinding(["--e2e"], /^dependency: tauri-plugin-wdio(?:-webdriver)? v[^ ]+ is in the release dependency tree$/);
} finally {
  rmSync(copied, { recursive: true });
}
