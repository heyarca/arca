import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFile, chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { URL, fileURLToPath } from "node:url";

const source = fileURLToPath(new URL("../../speaker-diarizer", import.meta.url));
const pins = JSON.parse(await readFile(new URL("./speaker-models.json", import.meta.url), "utf8"));

export async function stageSpeakerDiarizer(destination) {
  const args = ["swift", "build", "--package-path", source, "--configuration", "release", "--arch", "arm64", "--disable-automatic-resolution"];
  execFileSync("/usr/bin/xcrun", args, { stdio: "inherit" });
  const built = execFileSync("/usr/bin/xcrun", [...args, "--show-bin-path"], { encoding: "utf8" }).trim();
  const helper = path.join(destination, "arca-speaker-diarizer");
  const models = path.join(destination, "models");
  await mkdir(models, { recursive: true });
  await copyFile(path.join(built, "arca-speaker-diarizer"), helper);
  await chmod(helper, 0o755);
  const upstream = path.join(source, ".build", "checkouts", "FluidAudio");
  await copyFile(path.join(upstream, "LICENSE"), path.join(destination, "FluidAudio-LICENSE"));
  for (const license of ["fastcluster-LICENSE.md", "vbx-LICENSE.md"]) {
    await copyFile(path.join(upstream, "ThirdPartyLicenses", license), path.join(destination, license));
  }

  await stageFiles(models, pins, 15_000_000, fetchModel);
  await stageNemotronModels(path.join(models, "nemotron"));
}

export async function stageNemotronModels(nemotron, download = fetchModel) {
  const localPins = await stageFiles(nemotron, pins.nemotron, 100_000_000, download);
  await copyFile(new URL("./speaker-nemotron-LICENSE", import.meta.url), path.join(nemotron, "LICENSE"));
  await writeFile(path.join(nemotron, "checksums.json"), JSON.stringify(localPins));
}

async function stageFiles(directory, { repository, revision, files }, limit, download) {
  const base = `https://huggingface.co/${repository}/resolve/${revision}`;
  const localPins = {};
  for (const [remote, expected] of Object.entries(files)) {
    const relative = remote.replace(/^split\//, "");
    localPins[relative] = expected;
    const target = path.join(directory, relative);
    if (verified(await readFile(target).catch(() => null), expected)) continue;
    const bytes = download(`${base}/${remote}`, limit);
    if (!verified(bytes, expected)) throw new Error(`Speaker model checksum mismatch: ${remote}`);
    await mkdir(path.dirname(target), { recursive: true });
    await writeFile(target, bytes);
  }
  return localPins;
}

function fetchModel(url, limit) {
  return execFileSync("/usr/bin/curl", ["-q", "--fail", "--silent", "--show-error", "--location",
    "--proto", "=https", "--proto-redir", "=https", "--retry", "2", "--connect-timeout", "20",
    "--max-time", "180", "--max-filesize", String(limit), url], { maxBuffer: limit });
}

function verified(bytes, expected) {
  if (!bytes) return false;
  const git = expected.length === 40;
  const hash = createHash(git ? "sha1" : "sha256");
  if (git) hash.update(`blob ${bytes.length}\0`);
  return hash.update(bytes).digest("hex") === expected;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv.length !== 3) throw new Error("Usage: stage-speaker-diarizer.mjs <resource-directory>");
  await stageSpeakerDiarizer(path.resolve(process.argv[2]));
}
