import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";

export function buildScreenSnapshot() {
  if (process.platform !== "darwin") return;
  mkdirSync("dist/electron", { recursive: true });
  const arch = process.arch === "x64" ? "x86_64" : process.arch;
  execFileSync("/usr/bin/xcrun", ["swiftc", "-O", "-parse-as-library", "-target", arch + "-apple-macos15.0",
    "scripts/screen-snapshot.swift", "-o", "dist/electron/screen-snapshot"], { stdio: "inherit" });
}
