import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, extname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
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
// on, checked against the built bundle: every NS*UsageDescription key must be
// one of the permitted set (microphone and system audio capture) and present,
// and the entitlement set must match exactly. Derived from
// src-tauri/Info.plist and src-tauri/entitlements.plist as of 2026-11-27.
// The expectations live here, never in the files under test.
export const usageExpectations = {
  permitted: ["NSMicrophoneUsageDescription", "NSAudioCaptureUsageDescription"],
};

export function checkInfoPlist(plist) {
  if (!isObject(plist)) throw new Error("Info.plist is not a dictionary");
  const described = Object.keys(plist).filter((key) => /^NS.*UsageDescription$/.test(key));
  const unexpected = described.filter((key) => !usageExpectations.permitted.includes(key));
  if (unexpected.length > 0) {
    throw new Finding(`Info.plist: unexpected usage descriptions: ${unexpected.join(", ")}`);
  }
  for (const key of usageExpectations.permitted) {
    const value = plist[key];
    if (typeof value !== "string" || value.trim() === "") {
      throw new Finding(`Info.plist: ${key} is missing or empty`);
    }
  }
}

export const entitlementExpectations = {
  release: { "com.apple.security.device.audio-input": true },
  e2e: { "com.apple.security.device.audio-input": true },
  distribution: { "com.apple.security.device.audio-input": true },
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

// Local release and e2e builds are bundle-signed ad hoc through
// bundle.macOS.signingIdentity "-", so the signature carries
// entitlements.plist and the hardened runtime. A distribution build replaces
// the identity with Developer ID and keeps the same entitlement set.
export function expectedSignature(mode) {
  if (mode === "distribution") return "developer-id";
  if (mode !== "release" && mode !== "e2e") throw new Error(`Unknown signing mode: ${mode}`);
  return "adhoc";
}

export function parseCodesignDisplay(output) {
  const line = (prefix) =>
    output
      .split("\n")
      .map((entry) => entry.trim())
      .find((entry) => entry.startsWith(prefix));
  const flags = line("CodeDirectory")?.match(/flags=0x[0-9a-fA-F]+\(([^)]*)\)/)?.[1] ?? "";
  const names = flags.split(",").map((name) => name.trim());
  // A bound Info.plist reads "Info.plist entries=N"; an unbound one reads
  // "Info.plist=not bound". Sealed resources read "Sealed Resources version=2
  // rules=13 files=680" or "Sealed Resources=none".
  const infoPlist = line("Info.plist") ?? "";
  // codesign writes "Sealed Resources version=2 ..." or "Sealed Resources=none".
  const sealed = (line("Sealed Resources") ?? "")
    .slice("Sealed Resources".length)
    .replace(/^=\s*/, "")
    .trim();
  return {
    adhoc: names.includes("adhoc"),
    linkerSigned: names.includes("linker-signed"),
    runtime: names.includes("runtime"),
    infoPlistBound: /^Info\.plist entries=\d+/.test(infoPlist),
    sealedResources: sealed !== "" && sealed !== "none" && sealed.includes("version="),
    developerId: (line("Authority=") ?? "").includes("Developer ID Application"),
    teamIdentifier: (line("TeamIdentifier=") ?? "").slice("TeamIdentifier=".length).trim(),
  };
}

// The entitlements payload follows an "Executable=..." line on stdout.
export function xmlEntitlements(raw) {
  const at = typeof raw === "string" ? raw.indexOf("<?xml") : -1;
  return at === -1 ? "" : raw.slice(at);
}

export function checkBundleSignature(signature, expected = "adhoc") {
  if (signature.linkerSigned) {
    throw new Finding(
      "signature: the bundle is only linker-signed, so entitlements.plist was never embedded; set bundle.macOS.signingIdentity (\"-\" signs ad hoc with entitlements.plist and the hardened runtime)",
    );
  }
  if (!signature.runtime) {
    throw new Finding(
      "signature: the hardened runtime is not enabled; sign with --options runtime (the ad hoc signingIdentity build applies it)",
    );
  }
  if (!signature.infoPlistBound) {
    throw new Finding(
      "signature: the bundle Info.plist is not bound to the signature; set bundle.macOS.signingIdentity",
    );
  }
  if (!signature.sealedResources) {
    throw new Finding(
      "signature: the bundle has no sealed resources; set bundle.macOS.signingIdentity",
    );
  }
  if (expected === "adhoc" && !signature.adhoc) {
    throw new Finding("signature: expected an ad-hoc signature for a local build");
  }
  if (expected === "developer-id") {
    if (!signature.developerId) {
      throw new Finding(
        "signature: expected a Developer ID Application authority for distribution",
      );
    }
    if (signature.teamIdentifier === "" || signature.teamIdentifier === "not set") {
      throw new Finding(
        "signature: expected a team identifier on the distribution signature",
      );
    }
  }
}

// An empty entitlements payload means the signature carries no entitlements
// at all; that is a missing-signing finding, not a parse error.
export function checkRawEntitlements(xml) {
  if (typeof xml !== "string" || xml.trim() === "") {
    throw new Finding(
      "entitlements: the signature carries no entitlements; set bundle.macOS.signingIdentity (\"-\" signs ad hoc with entitlements.plist)",
    );
  }
}

export async function runReleaseChecks({
  mode,
  checkDependencies,
  checkConfiguration,
  checkFrontend,
  checkReleaseAcl,
  checkBinary,
  checkSignedBundle,
  checkListener,
}) {
  checkDependencies(mode === "e2e");
  const frontend = checkConfiguration();
  checkFrontend(frontend);
  checkReleaseAcl();
  const executable = checkBinary();
  checkSignedBundle(executable, mode);
  await checkListener(executable);
  return executable;
}

function run(executable, args, { requireSilent = false, stream = "stdout" } = {}) {
  const result = spawnSync(executable, args, { cwd: desktop, encoding: "utf8" });
  if (result.error) throw result.error;
  if (result.status !== 0 || (requireSilent && result.stderr.trim())) {
    throw new Error(`${executable} failed (${result.status ?? result.signal}): ${result.stderr.trim()}`);
  }
  return stream === "stderr" ? result.stderr : result.stdout;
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

// Checks the built bundle at `appBundle` (the .app directory). Exported so
// the fixture test runs the real codesign invocations on a tiny signed app.
export function checkSignedBundle(executablePath, mode) {
  // codesign verifies and reports the bundle, not the nested executable:
  // <app>.app/Contents/MacOS/<executable>.
  const appBundle = dirname(dirname(dirname(executablePath)));
  const info = JSON.parse(run("/usr/bin/plutil", ["-convert", "json", "-o", "-", join(appBundle, "Contents", "Info.plist")]));
  try {
    checkInfoPlist(info);
  } catch (error) {
    throw new Finding(error.message);
  }
  let display;
  try {
    // codesign -dvv writes its metadata to stderr.
    display = run("/usr/bin/codesign", ["-dvv", appBundle], { stream: "stderr" });
  } catch (error) {
    throw new Finding(
      `signature: codesign could not read a signature; set bundle.macOS.signingIdentity (${error.message})`,
    );
  }
  try {
    checkBundleSignature(parseCodesignDisplay(display), expectedSignature(mode));
  } catch (error) {
    throw new Finding(error.message);
  }
  try {
    // Independent verification: never trust display fields alone.
    run("/usr/bin/codesign", ["--verify", "--strict", appBundle]);
  } catch (error) {
    throw new Finding(`signature: codesign --verify --strict failed (${error.message})`);
  }
  const raw = run("/usr/bin/codesign", ["-d", "--entitlements", "-", "--xml", appBundle]);
  const xml = xmlEntitlements(raw);
  const directory = mkdtempSync(join(tmpdir(), "arca-release-entitlements-"));
  try {
    checkRawEntitlements(xml);
    const plistPath = join(directory, "entitlements.plist");
    writeFileSync(plistPath, xml);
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
      distribution: { type: "boolean" },
      "config-dir": { type: "string" },
    } });
    if ((values.e2e ? 1 : 0) + (values.distribution ? 1 : 0) > 1) {
      throw new Error("Choose exactly one signing mode");
    }
    if (values.e2e && values["config-dir"] !== undefined) {
      throw new Error("Negative controls must run independently");
    }
    if (process.platform !== "darwin" || process.env.TAURI_CONFIG !== undefined) {
      throw new Error("Run the macOS release check without a TAURI_CONFIG override");
    }
    await runReleaseChecks({
      mode: values.e2e ? "e2e" : values.distribution ? "distribution" : "release",
      checkDependencies: (e2e) => checkDependencies(e2e),
      checkConfiguration: () => checkConfiguration(resolve(values["config-dir"] ?? join(desktop, "apps/desktop/src-tauri"))),
      checkFrontend,
      checkReleaseAcl,
      checkBinary,
      checkSignedBundle,
      checkListener,
    });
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
