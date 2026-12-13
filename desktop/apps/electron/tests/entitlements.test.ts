// The hardened runtime refuses a TCC service whose entitlement the signed app
// lacks: no prompt appears and the access reads as denied. Every usage
// description Arca declares for such a service must come with its entitlement.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

const root = join(import.meta.dirname, "..");
const requiredEntitlement: Record<string, string> = {
  NSMicrophoneUsageDescription: "com.apple.security.device.audio-input",
  NSCalendarsFullAccessUsageDescription: "com.apple.security.personal-information.calendars",
  NSAppleEventsUsageDescription: "com.apple.security.automation.apple-events",
};

it("signs the app with the hardened-runtime entitlement for every declared usage description", () => {
  const config = readFileSync(join(root, "electron-builder.yml"), "utf8");
  const described = [...config.matchAll(/^\s+(NS\w+UsageDescription):/gm)].map((match) => match[1]!);
  const granted = [...readFileSync(join(root, "build/entitlements.mac.plist"), "utf8").matchAll(/<key>([^<]+)<\/key><true\/>/g)].map((match) => match[1]!);
  expect(described).toContain("NSCalendarsFullAccessUsageDescription");
  const missing = described.filter((key) => key in requiredEntitlement && !granted.includes(requiredEntitlement[key]!));
  expect(missing).toEqual([]);
});

it("preserves native TCC entitlements when Builder signs the bundled executables", () => {
  const config = readFileSync(join(root, "electron-builder.yml"), "utf8");
  const inherited = config.match(/^ {2}entitlementsInherit: (\S+)$/m)?.[1];
  expect(inherited).toBeDefined();
  const keys = [...readFileSync(join(root, inherited!), "utf8").matchAll(/<key>([^<]+)<\/key><true\/>/g)]
    .map(match => match[1]);
  expect(keys).toEqual(expect.arrayContaining(Object.values(requiredEntitlement)));
});
