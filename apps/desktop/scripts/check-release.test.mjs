import assert from "node:assert/strict";
import test from "node:test";
import {
  checkBundleSignature,
  checkEntitlements,
  checkInfoPlist,
  checkRawEntitlements,
  checkSignedBundle,
  entitlementExpectations,
  expectedSignature,
  parseCodesignDisplay,
  runReleaseChecks,
  usageExpectations,
  xmlEntitlements,
} from "./check-release.mjs";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { tmpdir } from "node:os";

const plist = {
  NSMicrophoneUsageDescription: "Arca uses the microphone to record meetings and voice notes.",
  NSAudioCaptureUsageDescription: "Arca records the meeting audio from other apps too.",
};

test("a complete Info.plist and exact entitlements pass in both signing modes", () => {
  checkInfoPlist(plist);
  for (const mode of Object.keys(entitlementExpectations)) {
    checkEntitlements({ "com.apple.security.device.audio-input": true }, mode);
  }
});

test("an extra entitlement fails", () => {
  assert.throws(
    () => checkEntitlements({
      "com.apple.security.device.audio-input": true,
      "com.apple.security.personal-information.location": true,
    }),
    /differ from the expected/,
  );
});

test("a changed entitlement value fails", () => {
  assert.throws(
    () => checkEntitlements({ "com.apple.security.device.audio-input": false }),
    /differ from the expected/,
  );
});

test("a missing usage description fails", () => {
  assert.throws(
    () => checkInfoPlist({ NSMicrophoneUsageDescription: "Arca uses the microphone." }),
    /NSAudioCaptureUsageDescription/,
  );
});

test("an empty usage description fails", () => {
  assert.throws(
    () => checkInfoPlist({ ...plist, NSMicrophoneUsageDescription: "  " }),
    /NSMicrophoneUsageDescription/,
  );
});

test("a speech recognition usage description fails", () => {
  assert.throws(
    () => checkInfoPlist({ ...plist, NSSpeechRecognitionUsageDescription: "Speech dictation." }),
    /unexpected usage descriptions: NSSpeechRecognitionUsageDescription/,
  );
});

test("a camera usage description fails", () => {
  assert.throws(
    () => checkInfoPlist({ ...plist, NSCameraUsageDescription: "Camera access." }),
    /unexpected usage descriptions: NSCameraUsageDescription/,
  );
});

// Fixture shapes of `codesign -dvv` output.
const linkerSigned = `Executable=/tmp/Arca.app/Contents/MacOS/Arca
Identifier=com.thezone.arca.desktop
Format=app bundle with Mach-O universal (x86_64 arm64)
CodeDirectory v=20500 size=173 flags=0x20002(adhoc,linker-signed)
	Hashes=1+2 di=0
Signature=adhoc
Info.plist=not bound
TeamIdentifier=not set
Sealed Resources=none
Internal requirements count=1 size=8
`;
// A bundle signed ad hoc WITHOUT --options runtime.
const adhocNoRuntime = `Executable=/tmp/Arca.app/Contents/MacOS/Arca
Identifier=com.thezone.arca.desktop
Format=app bundle with Mach-O thin (arm64)
CodeDirectory v=20500 size=48185 flags=0x2(adhoc) hashes=1495+7 location=embedded
Signature=adhoc
Info.plist entries=16
TeamIdentifier=not set
Sealed Resources version=2 rules=13 files=1
Internal requirements count=0 size=12
`;
// Verbatim `codesign -dvv` stderr of the real release bundle (integration
// log 662, GATE-P2 on 79e807b7).
const bundleSignedAdhoc = `Executable=/Users/junhoyeo/arca-app-worktrees/desk-integrate/desktop/target/release/bundle/macos/Arca.app/Contents/MacOS/arca-desktop
Identifier=com.thezone.arca.desktop
Format=app bundle with Mach-O thin (arm64)
CodeDirectory v=20500 size=48185 flags=0x10002(adhoc,runtime) hashes=1495+7 location=embedded
Signature=adhoc
Info.plist entries=16
TeamIdentifier=not set
Runtime Version=26.5.0
Sealed Resources version=2 rules=13 files=1
Internal requirements count=0 size=12
`;
const developerId = `Executable=/tmp/Arca.app/Contents/MacOS/Arca
Identifier=com.thezone.arca.desktop
Format=app bundle with Mach-O universal (x86_64 arm64)
CodeDirectory v=20500 size=76000 flags=0x10000(runtime)
Authority=Developer ID Application: Arca Labs (TEAMIDXX)
Authority=Developer ID Certification Authority
Authority=Apple Root CA
Signed Time=...
Info.plist entries=27
TeamIdentifier=TEAMIDXX
Sealed Resources version=2 rules=13 files=680
Internal requirements count=6 size=1240
`;

test("codesign display parses the three signature kinds", () => {
  assert.deepEqual(parseCodesignDisplay(linkerSigned), {
    adhoc: true,
    linkerSigned: true,
    runtime: false,
    infoPlistBound: false,
    sealedResources: false,
    developerId: false,
    teamIdentifier: "not set",
  });
  const adhoc = parseCodesignDisplay(bundleSignedAdhoc);
  assert.equal(adhoc.linkerSigned, false);
  assert.equal(adhoc.adhoc, true);
  assert.equal(adhoc.runtime, true);
  assert.equal(adhoc.infoPlistBound, true);
  assert.equal(adhoc.sealedResources, true);
  const noRuntime = parseCodesignDisplay(adhocNoRuntime);
  assert.equal(noRuntime.adhoc, true);
  assert.equal(noRuntime.runtime, false);
  const dist = parseCodesignDisplay(developerId);
  assert.equal(dist.adhoc, false);
  assert.equal(dist.runtime, true);
  assert.equal(dist.developerId, true);
  assert.equal(dist.teamIdentifier, "TEAMIDXX");
});

test("a signature without the hardened runtime fails in every mode", () => {
  const parsed = parseCodesignDisplay(adhocNoRuntime);
  assert.throws(
    () => checkBundleSignature(parsed, expectedSignature("release")),
    /hardened runtime is not enabled/,
  );
  assert.throws(
    () => checkBundleSignature(parsed, expectedSignature("e2e")),
    /hardened runtime is not enabled/,
  );
  assert.throws(
    () => checkBundleSignature(parsed, "distribution"),
    /hardened runtime is not enabled/,
  );
});

test("the entitlements payload skips the Executable line", () => {
  const raw = `Executable=/tmp/Arca.app/Contents/MacOS/arca-desktop
<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict/></plist>`;
  assert.match(xmlEntitlements(raw), /^<\?xml/);
  assert.equal(xmlEntitlements("Executable=only\n"), "");
});

test("a linker-only signature fails and names signingIdentity", () => {
  assert.throws(
    () => checkBundleSignature(parseCodesignDisplay(linkerSigned), expectedSignature("release")),
    /linker-signed.*signingIdentity/s,
  );
});

test("an unbound Info.plist or missing sealed resources fail", () => {
  const noSeal = { ...parseCodesignDisplay(bundleSignedAdhoc), sealedResources: false };
  assert.throws(() => checkBundleSignature(noSeal, expectedSignature("release")), /sealed resources/);
  const unbound = { ...parseCodesignDisplay(bundleSignedAdhoc), infoPlistBound: false };
  assert.throws(() => checkBundleSignature(unbound, expectedSignature("release")), /Info.plist is not bound/);
});

test("a bundle-signed ad hoc signature passes locally and Developer ID passes for distribution", () => {
  checkBundleSignature(parseCodesignDisplay(bundleSignedAdhoc), expectedSignature("release"));
  checkBundleSignature(parseCodesignDisplay(bundleSignedAdhoc), expectedSignature("e2e"));
  checkBundleSignature(parseCodesignDisplay(developerId), "distribution");
});

test("empty codesign entitlements output is a finding, not a parse error", () => {
  assert.throws(() => checkRawEntitlements(""), /carries no entitlements.*signingIdentity/s);
  assert.throws(() => checkRawEntitlements("   \n"), /carries no entitlements/);
  assert.doesNotThrow(() => checkRawEntitlements("<?xml version=\"1.0\"?><plist><dict/></plist>"));
});

test("the gate passes a real ad hoc signed bundle built in a temp dir", () => {
  const root = mkdtempSync(join(tmpdir(), "arca-gate-fixture-"));
  try {
    const app = join(root, "Arca.app");
    mkdirSync(join(app, "Contents", "MacOS"), { recursive: true });
    copyFileSync("/usr/bin/true", join(app, "Contents", "MacOS", "arca-desktop"));
    writeFileSync(
      join(app, "Contents", "Info.plist"),
      `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.thezone.arca.fixture</string>
<key>CFBundleExecutable</key><string>arca-desktop</string>
<key>CFBundleName</key><string>Arca</string>
<key>NSMicrophoneUsageDescription</key><string>Arca uses the microphone to record meetings and voice notes.</string>
<key>NSAudioCaptureUsageDescription</key><string>Arca records the meeting audio from other apps too.</string>
</dict></plist>`,
    );
    writeFileSync(
      join(root, "entitlements.plist"),
      `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>com.apple.security.device.audio-input</key><true/></dict></plist>`,
    );
    const signing = spawnSync("/usr/bin/codesign", [
      "-s", "-", "--options", "runtime", "--entitlements", join(root, "entitlements.plist"),
      "--force", app,
    ], { encoding: "utf8" });
    assert.equal(signing.status, 0, `fixture signing failed: ${signing.stderr}`);
    checkSignedBundle(join(app, "Contents", "MacOS", "arca-desktop"), "release");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("the release composition signs and then listens on the checked binary", async () => {
  const calls = [];
  const executable = "/tmp/Arca.app/Contents/MacOS/Arca";
  await runReleaseChecks({
    mode: "release",
    checkDependencies: (e2e) => calls.push(["dependencies", e2e]),
    checkConfiguration: () => {
      calls.push(["configuration"]);
      return "frontend";
    },
    checkFrontend: (frontend) => calls.push(["frontend", frontend]),
    checkReleaseAcl: () => calls.push(["acl"]),
    checkBinary: () => {
      calls.push(["binary"]);
      return executable;
    },
    checkSignedBundle: (path, mode) => calls.push(["signed", path, mode]),
    checkListener: async (path) => {
      calls.push(["listener", path]);
    },
  });
  assert.deepEqual(calls, [
    ["dependencies", false],
    ["configuration"],
    ["frontend", "frontend"],
    ["acl"],
    ["binary"],
    ["signed", executable, "release"],
    ["listener", executable],
  ]);
});
