import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { basename, extname, join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { assertReleaseAclManifest, assertReleasePolicy } from "./security-policy.mjs";

const desktop = fileURLToPath(new URL("../", import.meta.url));
const bundle = join(desktop, "target/release/bundle/macos/Arca.app/Contents");
const releaseId = "com.thezone.arca.desktop";
const plugin = /^tauri-plugin-wdio(?:-webdriver)? v\S+/m;
const imeMarkers = [
  "arca-e2e-ime-harness", "arca-e2e-ime-editor", "arca-e2e-ime-sends", "arca-e2e-ime-send",
  "arca-e2e-ime-load-draft", "arca-e2e-ime-clear", "arca-e2e-ime-events",
  "#ime-harness", "ime-harness-body", "Korean IME test harness", "한국어 입력기 테스트",
];
const binaryMarkers = [
  "tauri-plugin-wdio", "tauri_plugin_wdio", "wdio-webdriver", "plugin:wdio|",
  "wdio:default", "TAURI_WEBDRIVER_PORT", "security_evidence", "allow-security-evidence",
  ...imeMarkers,
];

class Finding extends Error {}

// The macOS usage descriptions and entitlements the recording feature relies
// on, checked against the built bundle: microphone and system audio capture
// must be declared, speech recognition must not be requested, and the
// entitlement set must match exactly. Derived from src-tauri/Info.plist and
// src-tauri/entitlements.plist as of 2026-11-27. The expectations live here,
// never in the files under test.
export const usageExpectations = {
  required: ["NSMicrophoneUsageDescription", "NSAudioCaptureUsageDescription"],
  forbidden: ["NSSpeechRecognitionUsageDescription"],
};

export function checkInfoPlist(plist) {
  if (!isObject(plist)) throw new Error("Info.plist is not a dictionary");
  for (const key of usageExpectations.required) {
    const value = plist[key];
    if (typeof value !== "string" || value.trim() === "") {
      throw new Finding(`Info.plist: ${key} is missing or empty`);
    }
  }
  for (const key of usageExpectations.forbidden) {
    if (plist[key] !== undefined) {
      throw new Finding(`Info.plist: ${key} must not be requested`);
    }
  }
}

export const entitlementExpectations = {
  release: { "com.apple.security.device.audio-input": true },
  e2e: { "com.apple.security.device.audio-input": true },
};

export function checkEntitlements(entitlements, mode = "release") {
  const expected = entitlementExpectations[mode];
  if (!expected) throw new Error(`Unknown signing mode: ${mode}`);
  try {
    assert.deepStrictEqual(entitlements, expected);
  } catch {
    throw new Finding(
      `entitlements: ${JSON.stringify(entitlements)} differ from the expected ${JSON.stringify(expected)}`,
    );
  }
}

function run(executable, args, { requireSilent = false } = {}) {
  const result = spawnSync(executable, args, { cwd: desktop, encoding: "utf8" });
  if (result.error) throw result.error;
  if (result.status !== 0 || (requireSilent && result.stderr.trim())) {
    throw new Error(`${executable} failed (${result.status ?? result.signal}): ${result.stderr.trim()}`);
  }
  return result.stdout;
}

function checkDependencies(e2e) {
  // Tauri's release CLI enables the dependency's custom protocol feature.
  const features = e2e ? "tauri/custom-protocol,e2e" : "tauri/custom-protocol";
  const tree = run("cargo", ["tree", "-p", "arca-desktop", "-e", "normal", "--locked",
    "--prefix", "none", "--format", "{p}", "--features", features]);
  if (!tree.startsWith("arca-desktop v")) throw new Error("Could not read the release dependency tree");
  const match = tree.match(plugin);
  if (match) throw new Finding(`dependency: ${match[0].trim()} is in the release dependency tree`);
  if (/^tauri-plugin-single-instance v\S+/m.test(tree)) {
    throw new Finding("dependency: machine-wide single-instance rendezvous is in the release dependency tree");
  }
}

function json(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

function isObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

// Tauri uses RFC 7396: arrays replace, objects merge, null deletes.
function merge(target, patch) {
  if (!isObject(patch)) return patch;
  const entries = new Map(Object.entries(isObject(target) ? target : {}));
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) entries.delete(key);
    else entries.set(key, merge(entries.get(key), value));
  }
  return Object.fromEntries(entries);
}

function capabilitiesAt(directory) {
  const capabilities = new Map();
  for (const entry of readdirSync(directory, { recursive: true, withFileTypes: true })) {
    if (entry.isDirectory()) continue;
    const path = join(entry.parentPath, entry.name);
    if (entry.isSymbolicLink()) throw new Error(`Unsupported capability symlink: ${path}`);
    if (basename(entry.parentPath) === "schemas") continue;
    const extension = extname(entry.name);
    if (extension === ".toml" || extension === ".json5") {
      throw new Error(`Unsupported capability format: ${path}`);
    }
    if (extension !== ".json") continue;
    const contents = json(path);
    const list = Array.isArray(contents) ? contents : (contents?.capabilities ?? [contents]);
    if (!Array.isArray(list)) throw new Error(`Invalid capability file: ${path}`);
    for (const capability of list) {
      if (typeof capability?.identifier !== "string" || capabilities.has(capability.identifier)) {
        throw new Error(`Invalid or duplicate capability in ${path}`);
      }
      capabilities.set(capability.identifier, capability);
    }
  }
  return capabilities;
}

function checkConfiguration(directory) {
  let config = json(join(directory, "tauri.conf.json"));
  const files = readdirSync(directory);
  if (["tauri.conf.json5", "Tauri.toml", "tauri.macos.conf.json5", "Tauri.macos.toml"]
    .some((name) => files.includes(name))) {
    throw new Error("Unsupported release configuration format");
  }
  if (files.includes("tauri.macos.conf.json")) {
    config = merge(config, json(join(directory, "tauri.macos.conf.json")));
  }
  if (config?.identifier !== releaseId) throw new Finding("configuration: unexpected release identifier");
  const app = config.app;
  if (!isObject(app)) throw new Error("Missing release app configuration");
  const global = app.withGlobalTauri ?? app["with-global-tauri"];
  if (app.withGlobalTauri === true || app["with-global-tauri"] === true) {
    throw new Finding("configuration: withGlobalTauri is enabled");
  }
  if (global !== undefined && global !== false) throw new Error("Invalid withGlobalTauri value");

  const available = capabilitiesAt(join(directory, "capabilities"));
  const selected = app.security?.capabilities ?? [];
  if (!Array.isArray(selected)) throw new Error("Invalid release capability list");
  const resolved = selected.length === 0 ? [...available.values()] : selected.map((entry) =>
    typeof entry === "string" ? available.get(entry) : entry);
  for (const capability of resolved) {
    if (typeof capability?.identifier !== "string" || !Array.isArray(capability.permissions)) {
      throw new Error("Could not resolve a release capability and its permissions");
    }
    for (const permission of capability.permissions) {
      const name = typeof permission === "string" ? permission : permission?.identifier;
      if (typeof name !== "string") throw new Error(`Invalid permission in ${capability.identifier}`);
      if (/^wdio(?:-webdriver)?:/.test(name)) {
        throw new Finding(`permission: ${name} is granted by ${capability.identifier}`);
      }
    }
  }
  try {
    assertReleasePolicy(app, resolved);
  } catch (error) {
    throw new Finding(`security policy: ${error.message}`);
  }
  const frontendDist = config.build?.frontendDist;
  if (typeof frontendDist !== "string" || !frontendDist || /^[a-z][a-z\d+.-]*:/i.test(frontendDist)) {
    throw new Error("The release frontend must be a local asset directory");
  }
  return resolve(directory, frontendDist);
}

function checkFrontend(directory) {
  const entries = readdirSync(directory, { recursive: true, withFileTypes: true });
  if (!entries.some((entry) => entry.isFile() && entry.parentPath === directory && entry.name === "index.html")) {
    throw new Error("The release frontend index is missing");
  }
  // Embedded assets can be compressed in the executable; audit their packaging inputs too.
  for (const entry of entries) {
    if (entry.isDirectory()) continue;
    const path = join(entry.parentPath, entry.name);
    if (!entry.isFile()) throw new Error(`Could not inspect release asset: ${path}`);
    const asset = readFileSync(path);
    const marker = imeMarkers.find((value) => asset.includes(value));
    if (marker) throw new Finding(`frontend: found ${marker} in ${path}`);
  }
}

function checkReleaseAcl() {
  const build = join(desktop, "target/release/build");
  const candidates = readdirSync(build, { withFileTypes: true }).filter((entry) =>
    /^arca-desktop-[a-f0-9]+$/.test(entry.name));
  let checked = 0;
  for (const entry of candidates) {
    const directory = join(build, entry.name);
    if (!entry.isDirectory()) throw new Error(`Invalid release build directory: ${directory}`);
    const contents = readdirSync(directory);
    if (!contents.includes("out") && !contents.includes("root-output")) continue;
    const out = readFileSync(join(directory, "root-output"), "utf8").trim();
    if (out !== join(directory, "out")) throw new Error(`Unexpected release OUT_DIR: ${out}`);
    const manifest = json(join(out, "acl-manifests.json"));
    try {
      assertReleaseAclManifest(manifest);
    } catch (error) {
      throw new Finding(`release ACL: ${error.message}`);
    }
    checked++;
  }
  if (!checked) throw new Error("No release OUT_DIR ACL manifest could be read");
}

function checkBinary() {
  const info = join(bundle, "Info.plist");
  const plist = (key) => run("/usr/libexec/PlistBuddy", ["-c", `Print :${key}`, info]).trim();
  if (plist("CFBundleIdentifier") !== releaseId) throw new Finding("bundle: unexpected release identifier");
  const executable = plist("CFBundleExecutable");
  if (!/^[A-Za-z0-9_-]+$/.test(executable)) throw new Error("Invalid bundle executable");
  const path = join(bundle, "MacOS", executable);
  const binary = readFileSync(path);
  if (!binary.length) throw new Error("The release executable is empty");
  const marker = binaryMarkers.find((entry) => binary.includes(entry));
  if (marker) throw new Finding(`binary: found ${marker}`);
  return path;
}

function checkSignedBundle(appPath, mode) {
  const info = JSON.parse(run("/usr/bin/plutil", ["-convert", "json", "-o", "-", join(bundle, "Info.plist")]));
  try {
    checkInfoPlist(info);
  } catch (error) {
    throw new Finding(error.message);
  }
  const raw = run("/usr/bin/codesign", ["-d", "--entitlements", ":-", appPath]);
  const directory = mkdtempSync(join(desktop, "target/release-entitlements-"));
  try {
    const plistPath = join(directory, "entitlements.plist");
    writeFileSync(plistPath, raw);
    const entitlements = JSON.parse(run("/usr/bin/plutil", ["-convert", "json", "-o", "-", plistPath]));
    try {
      checkEntitlements(entitlements, mode);
    } catch (error) {
      throw new Finding(error.message);
    }
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

async function checkListener(path) {
  const home = mkdtempSync(join(desktop, "target/release-smoke-"));
  const app = spawn(path, [], {
    env: { ...process.env, HOME: home, CFFIXED_USER_HOME: home, TAURI_WEBDRIVER_PORT: "0" },
    stdio: ["ignore", "ignore", "inherit"],
  });
  const closed = new Promise((done) => app.once("close", done));
  try {
    await once(app, "spawn");
    // Inspect only this PID. A listener is a failure regardless of its port.
    for (let sample = 0; sample < 5; sample++) {
      await delay(300);
      if (app.exitCode !== null || app.signalCode !== null) {
        throw new Error("The uninstrumented app stopped during the listener check");
      }
      const fields = run("/usr/sbin/lsof", ["-nP", "-p", String(app.pid), "-F", "pftT"], {
        requireSilent: true,
      }).split("\n");
      if (fields[0] !== `p${app.pid}` || !fields.some((entry) => entry.startsWith("f"))) {
        throw new Error("Could not inspect the uninstrumented app's open files");
      }
      if (fields.includes("TST=LISTEN")) throw new Finding("smoke: the uninstrumented app is listening");
    }
  } finally {
    if (app.pid && app.exitCode === null && app.signalCode === null) app.kill("SIGKILL");
    await closed;
    rmSync(home, { recursive: true });
  }
}

async function main() {
  try {
    const { values } = parseArgs({ options: {
      e2e: { type: "boolean" },
      "config-dir": { type: "string" },
    } });
    if (values.e2e && values["config-dir"] !== undefined) {
      throw new Error("Negative controls must run independently");
    }
    if (process.platform !== "darwin" || process.env.TAURI_CONFIG !== undefined) {
      throw new Error("Run the macOS release check without a TAURI_CONFIG override");
    }
    checkDependencies(values.e2e);
    const frontend = checkConfiguration(resolve(values["config-dir"] ?? join(desktop, "apps/desktop/src-tauri")));
    checkFrontend(frontend);
    checkReleaseAcl();
    await checkListener(checkSignedBundle(checkBinary(), values.e2e ? "e2e" : "release"));
    console.log("Release check passed: no test dependencies, permissions, binary or frontend markers, unexpected entitlements or usage descriptions, or listeners.");
  } catch (error) {
    console.error(error.message);
    process.exitCode = error instanceof Finding ? 1 : 2;
  }
}

const invokedDirectly = process.argv[1] !== undefined
  && import.meta.url === pathToFileURL(resolve(process.argv[1])).href;
if (invokedDirectly) {
  await main();
}
