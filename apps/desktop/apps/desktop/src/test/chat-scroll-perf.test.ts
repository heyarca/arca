import { readFileSync } from "node:fs";
import { expect, test } from "vitest";

// Long-thread scroll cost (e2e/long-chat.html, 500 rows): one perspective root on the list measured
// ~2-3x cheaper per scroll than one per row. Guard the selector so it does not move back onto the rows.
test("long chat threads get one perspective root on the list, not on each row", () => {
  const css = readFileSync("src/styles/swift-chat.css", "utf8");
  expect(css).toMatch(/\.thread-messages:has\(> li:nth-child\(\d+\)\)\s*\{\s*perspective:/);
  expect(css).not.toMatch(/\.thread-messages[^{]*> li\s*\{[^}]*perspective:/);
});
