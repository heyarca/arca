import { execFileSync } from "node:child_process";
import { chmod, copyFile, mkdir, readdir } from "node:fs/promises";
import path from "node:path";
import { URL, fileURLToPath } from "node:url";

const source = fileURLToPath(new URL("../../speech-transcriber", import.meta.url));

export async function stageSpeechTranscriber(destination) {
  const args = ["swift", "build", "--package-path", source, "--configuration", "release", "--arch", "arm64", "--disable-automatic-resolution"];
  execFileSync("/usr/bin/xcrun", args, { stdio: "inherit" });
  const built = execFileSync("/usr/bin/xcrun", [...args, "--show-bin-path"], { encoding: "utf8" }).trim();
  await folder(destination);
  await place(path.join(built, "arca-speech-transcriber"), path.join(destination, "arca-speech-transcriber"), 0o755);
  // The engine compiles these on the customer's Mac and looks for them beside the helper.
  const shaders = "cohere-metal_CohereMetal.bundle";
  await folder(path.join(destination, shaders));
  for (const name of await readdir(path.join(built, shaders))) {
    await place(path.join(built, shaders, name), path.join(destination, shaders, name));
  }
  await place(path.join(source, ".build", "checkouts", "cohere-metal", "LICENSE"), path.join(destination, "cohere-metal-LICENSE"));
  for (const name of ["cohere-transcribe-LICENSE", "cohere-transcribe-NOTICE"]) {
    await place(path.join(source, name), path.join(destination, name));
  }
}

// SwiftPM keeps checkouts read-only and may hide them from other users. Everyone on the Mac runs this copy.
async function place(from, to, mode = 0o644) {
  await copyFile(from, to);
  await chmod(to, mode);
}

async function folder(directory) {
  await mkdir(directory, { recursive: true });
  await chmod(directory, 0o755);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv.length !== 3) throw new Error("Usage: stage-speech-transcriber.mjs <resource-directory>");
  await stageSpeechTranscriber(path.resolve(process.argv[2]));
}
