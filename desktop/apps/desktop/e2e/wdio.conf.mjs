import { execFileSync } from "node:child_process";
import { URL, fileURLToPath } from "node:url";

const bundle = new URL("../../../target/e2e/release/bundle/macos/Arca.app/", import.meta.url);
const infoPlist = fileURLToPath(new URL("Contents/Info.plist", bundle));
const identifier = execFileSync("/usr/libexec/PlistBuddy", ["-c", "Print :CFBundleIdentifier", infoPlist], {
  encoding: "utf8",
}).trim();

if (identifier !== "com.thezone.arca.desktop.e2e") {
  throw new Error(`Expected the instrumented bundle, received ${identifier}`);
}

export const config = {
  runner: "local",
  framework: "mocha",
  specs: [["launch", "ime-harness", "markdown-security"].map((name) => fileURLToPath(new URL(`./${name}.spec.mjs`, import.meta.url)))],
  maxInstances: 1,
  connectionRetryCount: 0,
  logLevel: "warn",
  reporters: ["spec"],
  services: [["@wdio/tauri-service", { driverProvider: "embedded" }]],
  capabilities: [{
    browserName: "tauri",
    "tauri:options": { application: fileURLToPath(new URL("Contents/MacOS/arca-desktop", bundle)) },
  }],
};
