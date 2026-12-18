// @vitest-environment node
import { build } from "vite";
import { expect, it } from "vitest";

async function emittedText(mode: "production" | "e2e") {
  const result = await build({ mode, logLevel: "silent", build: { write: false } });
  return (Array.isArray(result) ? result : [result]).flatMap((entry) => {
    if (!("output" in entry)) throw new Error("Expected a Vite build output.");
    return entry.output.flatMap((file) => file.type === "chunk" ? [file.code] : typeof file.source === "string" ? [file.source] : []);
  }).join("\n");
}

it("includes the IME harness only in the e2e build", async () => {
  const marker = "arca-e2e-ime-harness";
  const release = await emittedText("production");
  expect(release).not.toContain(marker);
  expect(release).not.toContain("#ime-harness");
  expect(release).not.toContain("Korean IME test harness");
  expect(release).not.toContain("ime-harness-body");
  const e2e = await emittedText("e2e");
  expect(e2e).toContain(marker);
  expect(e2e).toContain("#ime-harness");
  expect(e2e).toContain("ime-harness-body");
}, 30_000);
