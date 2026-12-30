import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import { chmod, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { test } from "node:test";
import { execFileSync } from "node:child_process";
import { nemotronChecksums } from "./stage-speaker-diarizer.mjs";
import { inspectRelease, parseArgs, verifySignature } from "./qualify-mac.mjs";

const commit = "a".repeat(40);
const team = "ABCDEFGHIJ";
const signature = `Authority=Developer ID Application: Fixture (${team})\nTeamIdentifier=${team}\nCDHash=0123ab\nCodeDirectory v=20500 flags=0x10000(runtime)\n`;
const permission = {
  "com.apple.security.device.audio-input": true,
  "com.apple.security.personal-information.calendars": true,
  "com.apple.security.automation.apple-events": true,
};
const info = {
  CFBundleIdentifier: "com.thezone.arca.desktop.electron",
  CFBundleShortVersionString: "1.0.0",
  LSMinimumSystemVersion: "15.0",
  NSMicrophoneUsageDescription: "Fixture",
  NSAudioCaptureUsageDescription: "Fixture",
  NSCalendarsFullAccessUsageDescription: "Fixture",
  NSAppleEventsUsageDescription: "Fixture",
};

const nemotron = "speaker-diarizer/models/nemotron/";
const nemotronFiles = Object.fromEntries(Object.keys(nemotronChecksums).map(name => [name, `fixture: ${name}`]));
const fixtureChecksums = Object.fromEntries(Object.entries(nemotronFiles)
  .map(([name, contents]) => [name, createHash("sha256").update(contents).digest("hex")]));
const weights = Object.keys(nemotronFiles).find(name => name.endsWith("/weights/weight.bin"));
const shader = name => `speech-transcriber/cohere-metal_CohereMetal.bundle/${name}.metal`;

async function fixture(t, { revision = commit, missingCalendarEntitlement = false, refusedTicket = false,
  missingSpeech = false, missingNemotron = false, corruptNemotron = false, shaderMode = 0o644,
  gatekeeperSource = "Notarized Developer ID" } = {}) {
  const temp = await mkdtemp(join(tmpdir(), "arca-qualification-test-"));
  t.after(() => rm(temp, { recursive: true, force: true }));
  const zip = join(temp, "release.zip");
  const dmg = join(temp, "release.dmg");
  await writeFile(zip, "zip fixture");
  await writeFile(dmg, "dmg fixture");
  const calls = [];
  const markers = Object.fromEntries(["pin", "fingerprint"].map(option => [option,
    execFileSync(process.execPath, [join(import.meta.dirname, "engine-patch-set.mjs"), option], { encoding: "utf8" })]));
  const execute = (tool, args, options) => {
    const cmd = basename(tool);
    const path = args.at(-1);
    calls.push([cmd, ...args]);
    if (cmd === "ditto") {
      const resources = join(path, "Arca.app/Contents/Resources");
      const files = {
        "release-build.json": JSON.stringify({ commit: revision }), "app.asar": "fixture",
        "engine/REVISION": markers.pin, "engine/ARCA_PATCH_SET": markers.fingerprint, "engine/ARCA_GIT_CARD": "1",
        "engine/ARCA_TOOLLESS": "2", "engine/ARCA_CODEX_FOLLOW_THROUGH": "1", "engine/ARCA_UNDO_TURN_START": "1",
        "engine/binMain.mjs": "fixture", "engine/node_modules/node-pty/package.json": "{}",
        "harnessd/arca-harnessd": "", "harnessd/arca-calendar-helper": "", "harnessd/arca-talk-model": "", "harnessd/arca-recording-resources": "",
        "notch/arca-notch": "", "notch/arca-character-body.png": "fixture", "screen-snapshot": "",
        "speaker-diarizer/arca-speaker-diarizer": "", "talk-voice": "", "whisper/talk-decoder": "", "engine/t3": "",
        [nemotron + "checksums.json"]: JSON.stringify(fixtureChecksums),
        [nemotron + "LICENSE"]: "fixture",
        ...Object.fromEntries(Object.entries(nemotronFiles)
          .filter(([name]) => !(missingNemotron && name === weights))
          .map(([name, contents]) => [nemotron + name,
            corruptNemotron && name === weights ? "x".repeat(contents.length) : contents])),
        "speech-transcriber/arca-speech-transcriber": "", [shader("Kernels")]: "fixture",
        ...(missingSpeech ? {} : { "whisper/whisper-cli": "", [shader("Alignment")]: "fixture" }),
      };
      return Promise.all(Object.entries(files).map(async ([name, body]) => {
        const file = join(resources, name);
        await mkdir(join(file, ".."), { recursive: true });
        await writeFile(file, body);
        await chmod(file, file.endsWith(".metal") ? shaderMode : name.startsWith(nemotron) ? 0o644 : 0o700);
      }));
    }
    if (cmd === "sw_vers") return args[0] === "-productVersion" ? "15.0\n" : "24A335\n";
    if (cmd === "lipo") return "arm64\n";
    if (cmd === "codesign" && args[1] === "--entitlements") {
      const permissions = { ...permission };
      if (missingCalendarEntitlement && path.endsWith("arca-calendar-helper")) {
        delete permissions["com.apple.security.personal-information.calendars"];
      }
      return JSON.stringify(permissions);
    }
    if (cmd === "codesign") return args[0] === "--display" ? signature : "";
    if (cmd === "plutil") return path === "-" ? options.input : JSON.stringify(info);
    if (cmd === "xcrun") {
      if (refusedTicket && path.endsWith(".dmg")) throw new Error("No notarization ticket");
      return "The validate action worked!";
    }
    if (cmd === "spctl") return `app: accepted\nsource=${gatekeeperSource}\n`;
    assert.fail(`Unexpected command: ${tool}`);
  };
  return {
    release: { zip, dmg, commit, team },
    dependencies: { execute, expectedNemotronChecksums: fixtureChecksums },
    calls,
  };
}

test("requires an explicit isolated and offline run with an exact revision and team", () => {
  const args = ["--isolated-offline", "release.zip", "release.dmg", commit, team, "evidence.json"];
  assert.equal(parseArgs(args).commit, commit);
  assert.throws(() => parseArgs(args.slice(1)), /Usage/);
  assert.throws(() => parseArgs(args.map(x => x === commit ? "HEAD" : x)), /Usage/);
  assert.throws(() => parseArgs(args.map(x => x === team ? 'ab" or true' : x)), /Usage/);
});

test("rejects ad hoc, foreign Team ID and debug-signed releases", () => {
  const options = { info: signature, entitlements: {}, team, required: [], runtime: true };
  assert.throws(() => verifySignature({ ...options, info: "Signature=adhoc" }), /identity/);
  assert.throws(() => verifySignature({ ...options, team: "ZYXWVUTSRQ" }), /team/);
  assert.throws(() => verifySignature({ ...options, info: signature.replace("(runtime)", "(none)") }), /runtime/);
  assert.throws(() => verifySignature({ ...options, entitlements: { "com.apple.security.get-task-allow": true } }), /Debug/);
});

test("binds signed code and notarization evidence to the official artifact hashes", async t => {
  const { release, dependencies, calls } = await fixture(t);
  const result = await inspectRelease(release, dependencies);
  assert.equal(result.pass, true, JSON.stringify(result.checks));
  assert.match(result.checks.artifacts.zip.sha256, /^[0-9a-f]{64}$/);
  assert.equal(Buffer.from(result.checks.artifacts.zip.sha512Base64, "base64").length, 64);
  assert.match(result.checks.artifacts.dmg.sha256, /^[0-9a-f]{64}$/);
  assert.equal(result.checks["app-build"].commit, commit);
  assert.equal(result.checks["harnessd/arca-calendar-helper"].entitlements["com.apple.security.personal-information.calendars"], true);
  assert(calls.some(([cmd, action, ...args]) => cmd === "codesign" && action === "--verify" && args.includes("--deep")));
  assert.deepEqual(new Set(calls.map(([cmd]) => cmd)), new Set(["sw_vers", "ditto", "codesign", "lipo", "plutil", "xcrun", "spctl"]));
  assert(calls.filter(([cmd]) => cmd === "xcrun").every(([, tool, action]) => tool === "stapler" && action === "validate"));
});

test("fails the release with missing signed resources, stale commit, or weak notarization evidence", async t => {
  const { release, dependencies } = await fixture(t, { missingCalendarEntitlement: true, missingSpeech: true,
    revision: "b".repeat(40), refusedTicket: true, gatekeeperSource: "Developer ID" });
  const result = await inspectRelease(release, dependencies);
  assert.equal(result.pass, false);
  assert.match(result.checks["app-build"].reason, /commit/);
  assert.match(result.checks["harnessd/arca-calendar-helper"].reason, /Missing entitlement/);
  assert.match(result.checks["whisper/whisper-cli"].reason, /ENOENT/);
  assert.match(result.checks["speech-shaders"].reason, /ENOENT/);
  assert.equal(result.checks["dmg-ticket"].status, "failed");
  assert.equal(result.checks["app-gatekeeper"].status, "failed");
});

test("fails the release when only the builder can read the speech shaders", async t => {
  const { release, dependencies } = await fixture(t, { shaderMode: 0o400 });
  const result = await inspectRelease(release, dependencies);
  assert.equal(result.pass, false);
  assert.match(result.checks["speech-shaders"].reason, /unreadable speech shader/);
});

test("fails a release with missing Nemotron weights", async t => {
  const { release, dependencies } = await fixture(t, { missingNemotron: true });
  const result = await inspectRelease(release, dependencies);
  assert.equal(result.pass, false);
  assert.match(result.checks["nemotron-resources"].reason, /weight\.bin/);
});

test("fails a release with same-size Nemotron weight corruption and intact pins", async t => {
  const { release, dependencies } = await fixture(t, { corruptNemotron: true });
  const result = await inspectRelease(release, dependencies);
  assert.equal(result.pass, false);
  assert.equal(result.checks["nemotron-resources"].reason, `Nemotron checksum mismatch: ${weights}`);
});

test("the notch release scan rejects an early proof hook and unreadable input", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "notch-scan-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const binary = join(root, "notch");
  const check = () => execFileSync("bash", [join(import.meta.dirname, "check-notch-release.sh"), binary], { stdio: "pipe" });
  assert.throws(check);
  const padding = "ordinary strings\n".repeat(100000);
  await writeFile(binary, padding);
  check();
  await writeFile(binary, "ARCA_NOTCH_PROOF\n" + padding);
  assert.throws(check);
});
