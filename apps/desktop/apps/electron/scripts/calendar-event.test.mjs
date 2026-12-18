import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const scripts = import.meta.dirname;

test("the calendar helper saves an all-day event on its civil day, without a time zone", { skip: process.platform !== "darwin" }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), "arca-calendar-event-"));
  try {
    const binary = path.join(dir, "calendar-event-test");
    execFileSync("/usr/bin/xcrun", ["swiftc", "-parse-as-library", "-target", "arm64-apple-macos15.0",
      path.join(scripts, "calendar-event-test.swift"), path.join(scripts, "calendar-event.swift"), "-o", binary]);
    assert.match(execFileSync(binary, { encoding: "utf8" }), /calendar-event: ok/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
