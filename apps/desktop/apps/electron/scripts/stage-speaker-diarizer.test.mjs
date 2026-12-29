import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { URL } from "node:url";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { stageNemotronModels } from "./stage-speaker-diarizer.mjs";

const pins = JSON.parse(await readFile(new URL("./speaker-models.json", import.meta.url), "utf8"));
const bundle = "Nemotron3Diarizer_c128_split_w8a8.mlmodelc";
const weights = `split/${bundle}/weights/weight.bin`;
const model = "learnable_sil_emb.bin";

test("the Nemotron revision and each of its shipped files are pinned", () => {
  assert.equal(pins.nemotron.repository, "FluidInference/nemotron-3-diarization-coreml");
  assert.equal(pins.nemotron.revision, "25a90f97f254428d4b30374b76af9c74fdee8327");
  const { files } = pins.nemotron;
  assert.deepEqual(Object.keys(files).sort(), [
    model, "pre_encode_proj_t.bin", `split/${bundle}/analytics/coremldata.bin`,
    `split/${bundle}/coremldata.bin`, `split/${bundle}/model.mil`, weights,
    "README.md", "CONVERSION_NOTES.md",
  ].sort());
  for (const hash of Object.values(files)) assert.match(hash, /^[a-f0-9]{64}$/);
  assert.equal(files[weights], "9a4c5de6ba011560713206b76c357d99ee596d1f1a58c66368b82834f9e12f95");
});

test("staging rejects a bad Nemotron download from the pinned path", async t => {
  const directory = await mkdtemp(join(tmpdir(), "arca-speaker-models-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const calls = [];
  await assert.rejects(stageNemotronModels(directory, url => {
    calls.push(url);
    return Buffer.from("invalid");
  }), /checksum mismatch: learnable_sil_emb\.bin/);
  assert.deepEqual(calls, [
    "https://huggingface.co/FluidInference/nemotron-3-diarization-coreml/resolve/" +
      "25a90f97f254428d4b30374b76af9c74fdee8327/learnable_sil_emb.bin",
  ]);
  await assert.rejects(readFile(join(directory, model)), { code: "ENOENT" });
});
