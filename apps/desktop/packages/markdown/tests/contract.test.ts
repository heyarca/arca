import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, test } from "vitest";
import { canonicalProjectionVersion, parse, projectCanonical, toPlainText } from "../src/core/index.js";
import type { BlockNode, ProjectionKey } from "../src/core/index.js";

const fixtures = new URL("../../../fixtures/markdown/", import.meta.url);
const contract = new URL("contract/", fixtures);
const inputs = process.env.ARCA_MARKDOWN_TEST_INPUTS ?? fileURLToPath(new URL("inputs/", fixtures));
const evidence = new URL("../../../../../docs/rust-rewrite/evidence/markdown/adversarial.json", import.meta.url);
const cases = readdirSync(contract).filter((name) => name.endsWith(".json")).map((name) => name.slice(0, -5)).sort();
const expectedCases = JSON.parse(readFileSync(new URL("contract-ids.json", import.meta.url), "utf8")) as readonly string[];
const classifications = new Set(["kept Arca behavior", "accepted difference", "Swift bug corrected"]);

interface ContractCase {
  inputId: string;
  difference: string;
  reason?: string;
  expected: {
    blocks: unknown;
    compact: string;
    search: string;
    blockSourceBytes?: readonly [number, number][];
  };
}

const key: ProjectionKey = {
  profile: "test-profile", collection: "test-collection", thread: "test-thread", message: "test-message",
  sourceRevision: "test-revision", projectionVersion: canonicalProjectionVersion,
};

function visibleShape(blocks: readonly BlockNode[]): unknown {
  const provenanceFields = new Set(["sourceSpan", "sourceUtf16", "sourceSegments", "id"]);
  return JSON.parse(JSON.stringify(blocks, (name, value: unknown) => provenanceFields.has(name) ? undefined : value));
}

function input(id: string): string {
  return readFileSync(resolve(inputs, `${id}.md`), "utf8");
}

describe("named Arca contract", () => {
  test("keeps the reviewed contract inventory", () => {
    expect(cases).toEqual(expectedCases);
  });

  test("covers the checked-in adversarial corpus without changing its inputs", () => {
    const corpus = JSON.parse(readFileSync(evidence, "utf8")) as { name: string; source: string }[];
    for (const { name, source } of corpus) {
      expect(expectedCases).toContain(`adv-${name}`);
      expect(input(`adv-${name}`)).toBe(source);
    }
  });

  test.each(expectedCases)("%s", (id) => {
    const { inputId, difference, reason, expected } = JSON.parse(readFileSync(new URL(`${id}.json`, contract), "utf8")) as ContractCase;
    expect(inputId).toBe(id);
    expect(classifications.has(difference)).toBe(true);
    if (difference !== "kept Arca behavior") expect(reason).toBeTruthy();
    const source = input(id);
    const document = parse(source, { profile: "arca" });
    expect(document.source).toBe(source);
    expect(visibleShape(document.blocks)).toEqual(expected.blocks);
    expect(toPlainText(document, "compact")).toBe(expected.compact);
    expect(toPlainText(document, "search")).toBe(expected.search);
    if (expected.blockSourceBytes) {
      expect(document.blocks.map(({ sourceSpan }) => [sourceSpan.start, sourceSpan.end])).toEqual(expected.blockSourceBytes);
    }
    for (const { run } of projectCanonical(document, key).runs) {
      expect(run.sourceSegments[0]?.textUtf16.start).toBe(0);
      expect(run.sourceSegments.at(-1)?.textUtf16.end).toBe(run.text.length);
    }
  });
});
