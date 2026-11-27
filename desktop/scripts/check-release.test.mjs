import assert from "node:assert/strict";
import test from "node:test";
import {
  checkBundleSignature,
  checkEntitlements,
  checkInfoPlist,
  checkRawEntitlements,
  entitlementExpectations,
  expectedSignature,
  parseCodesignDisplay,
  runReleaseChecks,
  usageExpectations,
} from "./check-release.mjs";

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
const bundleSignedAdhoc = `Executable=/tmp/Arca.app/Contents/MacOS/Arca
Identifier=com.thezone.arca.desktop
Format=app bundle with Mach-O universal (x86_64 arm64)
CodeDirectory v=20500 size=76000 flags=0x10200(adhoc,hardened)
Signature=adhoc
Info.plist=entries=27
TeamIdentifier=not set
Sealed Resources version=2 rules=13 files=680
Internal requirements count=1 size=8
`;
const developerId = `Executable=/tmp/Arca.app/Contents/MacOS/Arca
Identifier=com.thezone.arca.desktop
Format=app bundle with Mach-O universal (x86_64 arm64)
CodeDirectory v=20500 size=76000 flags=0x20000(hardened)
Authority=Developer ID Application: Arca Labs (TEAMIDXX)
Authority=Developer ID Certification Authority
Authority=Apple Root CA
Signed Time=...
Info.plist=entries=27
TeamIdentifier=TEAMIDXX
Sealed Resources version=2 rules=13 files=680
Internal requirements count=6 size=1240
`;

test("codesign display parses the three signature kinds", () => {
  assert.deepEqual(parseCodesignDisplay(linkerSigned), {
    adhoc: true,
    linkerSigned: true,
    infoPlistBound: false,
    sealedResources: false,
    developerId: false,
    teamIdentifier: "not set",
  });
  const adhoc = parseCodesignDisplay(bundleSignedAdhoc);
  assert.equal(adhoc.linkerSigned, false);
  assert.equal(adhoc.infoPlistBound, true);
  assert.equal(adhoc.sealedResources, true);
  const dist = parseCodesignDisplay(developerId);
  assert.equal(dist.adhoc, false);
  assert.equal(dist.developerId, true);
  assert.equal(dist.teamIdentifier, "TEAMIDXX");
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
