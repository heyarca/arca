import assert from "node:assert/strict";
import test from "node:test";
import {
  checkEntitlements,
  checkInfoPlist,
  entitlementExpectations,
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
    new RegExp(`${usageExpectations.forbidden[0]} must not be requested`),
  );
});
