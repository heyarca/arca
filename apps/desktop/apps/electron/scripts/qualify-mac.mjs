// Read-only distribution checks. Never launches the app, its helpers, or the DMG.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { constants, createReadStream } from "node:fs";
import { access, mkdtemp, open, readFile, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { validateEngine } from "./engine-patch-set.mjs";
import { nemotronChecksums, verified } from "./stage-speaker-diarizer.mjs";

const usage = "Usage: node scripts/qualify-mac.mjs --isolated-offline <release.zip> <release.dmg> <full Git SHA> <Developer ID team> <new-evidence.json>";
const bundleId = "com.thezone.arca.desktop.electron";
const floor = "15.0";
const audio = "com.apple.security.device.audio-input";
const calendar = "com.apple.security.personal-information.calendars";
const appleEvents = "com.apple.security.automation.apple-events";
const usageDescriptions = ["NSMicrophoneUsageDescription", "NSAudioCaptureUsageDescription",
  "NSCalendarsFullAccessUsageDescription", "NSAppleEventsUsageDescription"];
const nativeResources = {
  "harnessd/arca-harnessd": [audio, appleEvents],
  "harnessd/arca-calendar-helper": [calendar],
  "harnessd/arca-talk-model": [],
  "harnessd/arca-recording-resources": [],
  "notch/arca-notch": [],
  "screen-snapshot": [],
  "speaker-diarizer/arca-speaker-diarizer": [],
  "speech-transcriber/arca-speech-transcriber": [],
  "talk-voice": [],
  "whisper/talk-decoder": [],
  "whisper/whisper-cli": [],
  "engine/t3": [],
};

export function parseArgs(args) {
  const [mode, zip, dmg, commit, team, output] = args;
  if (args.length !== 6 || mode !== "--isolated-offline" || !zip.endsWith(".zip") || !dmg.endsWith(".dmg")
      || !/^[0-9a-f]{40}$/.test(commit) || !/^[A-Z0-9]{10}$/.test(team) || !output.endsWith(".json")) {
    throw new Error(usage);
  }
  return { zip: resolve(zip), dmg: resolve(dmg), commit, team, output: resolve(output) };
}

function nativeCommand(tool, args, { input, stderr = false } = {}) {
  const result = spawnSync(tool, args, { input, encoding: "utf8", env: { ...process.env, LC_ALL: "C" } });
  if (result.status !== 0) throw new Error(`${tool.split("/").pop()} ${args[0]} failed (${result.error?.code ?? result.signal ?? `exit ${result.status}`})`);
  // codesign display and Gatekeeper write results to stderr even on success.
  return stderr ? `${result.stdout}\n${result.stderr}` : result.stdout;
}

async function artifact(path, updater = false) {
  const entry = await stat(path);
  requireValue(entry.isFile() && entry.size > 0, "Expected a nonempty release file");
  const sha256 = createHash("sha256");
  const sha512 = updater ? createHash("sha512") : null;
  for await (const chunk of createReadStream(path)) {
    sha256.update(chunk);
    sha512?.update(chunk);
  }
  return { bytes: entry.size, sha256: sha256.digest("hex"), ...(sha512 ? { sha512Base64: sha512.digest("base64") } : {}) };
}

function requireValue(condition, reason) {
  if (!condition) throw new Error(reason);
}

export function buildMatch(plist, revision, commit) {
  requireValue(plist.CFBundleIdentifier === bundleId, "Unexpected app identifier");
  requireValue(plist.LSMinimumSystemVersion === floor, "Unexpected minimum macOS version");
  requireValue(typeof plist.CFBundleShortVersionString === "string" && plist.CFBundleShortVersionString.length,
    "Missing app version");
  requireValue(revision?.commit === commit, "Packaged commit does not match the release commit");
  for (const key of usageDescriptions) {
    requireValue(typeof plist[key] === "string" && plist[key].trim(), `Missing usage description: ${key}`);
  }
  return { identifier: bundleId, version: plist.CFBundleShortVersionString, minimumMacOS: floor, commit };
}

export function verifySignature({ info, entitlements, team, required, runtime }) {
  const identity = info.match(/^Authority=(Developer ID Application: .+)$/m)?.[1];
  const actualTeam = info.match(/^TeamIdentifier=(\S+)$/m)?.[1];
  const cdHash = info.match(/^CDHash=([0-9a-f]+)$/m)?.[1];
  requireValue(identity && actualTeam === team && cdHash, "Unexpected signature identity or team");
  if (runtime) requireValue(/^CodeDirectory .*\(runtime\)/m.test(info), "Hardened runtime is missing");
  for (const key of required) requireValue(entitlements[key] === true, `Missing entitlement: ${key}`);
  requireValue(entitlements["com.apple.security.get-task-allow"] !== true, "Debug entitlement is enabled");
  return { identity, team: actualTeam, cdHash, entitlements };
}

function verifyReleaseCode(path, { execute, team, required = [], app = false, image = false }) {
  const requirement = "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
    + ` and certificate leaf[subject.OU] = "${team}"`;
  execute("/usr/bin/codesign", ["--verify", "--strict", ...(app ? ["--deep"] : []), "-R", requirement, path]);
  const info = execute("/usr/bin/codesign", ["--display", "--verbose=4", path], { stderr: true });
  const xml = image ? "" : execute("/usr/bin/codesign", ["--display", "--entitlements", "-", "--xml", path]);
  const entitlements = xml.trim() ? JSON.parse(execute("/usr/bin/plutil", ["-convert", "json", "-o", "-", "-"], { input: xml })) : {};
  return verifySignature({ info, entitlements, team, required, runtime: !image });
}

const arm64 = (execute, path) => {
  const arch = execute("/usr/bin/lipo", ["-archs", path]).trim();
  requireValue(arch === "arm64", "Unexpected packaged architecture (expected arm64 only)");
  return arch;
};

export async function inspectNemotronResources(resources, expectedChecksums = nemotronChecksums) {
  const directory = join(resources, "speaker-diarizer/models/nemotron");
  const checksums = JSON.parse(await readFile(join(directory, "checksums.json"), "utf8"));
  for (const [name, expected] of Object.entries(expectedChecksums)) {
    requireValue(checksums[name] === expected, `Missing or incorrect Nemotron pin: ${name}`);
  }
  for (const [name, expected] of [["checksums.json"], ["LICENSE"], ...Object.entries(expectedChecksums)]) {
    const path = join(directory, name);
    const file = await stat(path).catch(error => {
      if (error.code !== "ENOENT") throw error;
    });
    requireValue(file?.isFile() && file.size > 0 && (file.mode & 0o004),
      `Missing or unreadable Nemotron resource: ${name}`);
    if (expected !== undefined) {
      requireValue(verified(await readFile(path), expected), `Nemotron checksum mismatch: ${name}`);
    }
  }
}

export async function inspectRelease({ zip, dmg, commit, team },
  { execute = nativeCommand, expectedNemotronChecksums = nemotronChecksums } = {}) {
  const evidence = { schema: 1, collectedAt: new Date().toISOString(), expected: { commit, team }, checks: {}, pass: false };
  const record = async (key, check) => {
    try {
      const details = await check();
      evidence.checks[key] = { status: "passed", ...details };
      return true;
    } catch (error) {
      // CLI errors can include a temporary or user path. Keep the evidence portable.
      evidence.checks[key] = { status: "failed", reason: error.path ? `File check failed (${error.code})` : error.message };
      return false;
    }
  };
  await record("host", () => ({ macOS: execute("/usr/bin/sw_vers", ["-productVersion"]).trim(),
    build: execute("/usr/bin/sw_vers", ["-buildVersion"]).trim(), architecture: process.arch }));
  const artifactsGood = await record("artifacts", async () => ({ zip: await artifact(zip, true), dmg: await artifact(dmg) }));
  if (!artifactsGood) return evidence;
  await record("dmg-signature", () => verifyReleaseCode(dmg, { execute, team, image: true }));
  await record("dmg-ticket", () => { execute("/usr/bin/xcrun", ["stapler", "validate", dmg]); });

  const unpacked = await mkdtemp(join(tmpdir(), "arca-qualification-"));
  try {
    const app = join(unpacked, "Arca.app");
    const contents = join(app, "Contents");
    const resources = join(contents, "Resources");
    if (!await record("unpack-zip", async () => { await execute("/usr/bin/ditto", ["-x", "-k", zip, unpacked]); })) return evidence;
    const signed = await record("app-signature", () => verifyReleaseCode(app, { execute, team, required: [audio, calendar, appleEvents], app: true }));
    if (!signed) return evidence;
    await record("app-build", async () => {
      const info = JSON.parse(execute("/usr/bin/plutil", ["-convert", "json", "-o", "-", join(contents, "Info.plist")]));
      const revision = JSON.parse(await readFile(join(resources, "release-build.json"), "utf8"));
      requireValue((await stat(join(resources, "app.asar"))).size > 0, "Missing Electron application archive");
      return { ...buildMatch(info, revision, commit), architecture: arm64(execute, join(contents, "MacOS", "Arca")) };
    });
    await record("app-ticket", () => { execute("/usr/bin/xcrun", ["stapler", "validate", app]); });
    await record("app-gatekeeper", () => {
      const assessment = execute("/usr/sbin/spctl", ["--assess", "--type", "execute", "--verbose=4", app], { stderr: true });
      requireValue(/^source=Notarized Developer ID\s*$/m.test(assessment), "Gatekeeper did not report Notarized Developer ID");
      return { source: "Notarized Developer ID" };
    });
    await record("engine-resources", async () => {
      validateEngine(join(resources, "engine"));
      await access(join(resources, "engine/node_modules/node-pty/package.json"));
    });
    for (const [name, required] of Object.entries(nativeResources)) {
      await record(name, async () => {
        const path = join(resources, name);
        await access(path, constants.X_OK);
        return { architecture: arm64(execute, path), ...verifyReleaseCode(path, { execute, team, required }) };
      });
    }
    await record("nemotron-resources", () => inspectNemotronResources(resources, expectedNemotronChecksums));
    await record("notch-art", async () => {
      requireValue((await stat(join(resources, "notch/arca-character-body.png"))).size > 0, "Missing notch art");
    });
    // Without these the helper reports every Mac as unsupported, and Arca quietly stays on Whisper.
    await record("speech-shaders", async () => {
      for (const name of ["Kernels", "Alignment"]) {
        const shader = await stat(join(resources, `speech-transcriber/cohere-metal_CohereMetal.bundle/${name}.metal`));
        requireValue(shader.size > 0 && shader.mode & 0o004, `Missing or unreadable speech shader: ${name}`);
      }
    });
    evidence.pass = Object.values(evidence.checks).every(({ status }) => status === "passed");
    return evidence;
  } finally {
    await rm(unpacked, { recursive: true, force: true });
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const options = parseArgs(process.argv.slice(2));
    requireValue(process.platform === "darwin" && process.arch === "arm64", "Run on Apple Silicon macOS");
    // Refuse to overwrite a prior evidence file, including through a symlink.
    const output = await open(options.output, "wx", 0o600);
    try {
      const evidence = await inspectRelease(options);
      await output.writeFile(`${JSON.stringify(evidence, null, 2)}\n`);
      process.exitCode = evidence.pass ? 0 : 1;
    } finally {
      await output.close();
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
