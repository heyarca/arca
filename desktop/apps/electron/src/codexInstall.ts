import { execFile } from "node:child_process";
import { createHash, verify } from "node:crypto";
import { constants, createWriteStream } from "node:fs";
import { access, mkdir, mkdtemp, rename, rm } from "node:fs/promises";
import { join } from "node:path";
import { pipeline } from "node:stream/promises";
import { promisify } from "node:util";

// Pin the engine-compatible Apple Silicon npm artifact, its integrity, and the npm
// registry signature over @openai/codex@<version>:<integrity>. This works without npm.
const version = "0.166.0-darwin-arm64";
const integrity = "sha512-5fWH6qqUInACcRADIewjlnRxDb4QLe0uriwehiZz0+viuAAB8I+WWefqw4xwHvyKaxeiGX4uK56+vrgfvFk3FQ==";
const signature = "MEYCIQCvwgFAitBJbD+PS4xN18kynTRKeMXbUYPaX6NRfqur/AIhAK7pDUdm+s43OY9KFbE67lkIp+4+tUoL0jxd1y+AYoHM";
const registryKey = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY6Ya7W++7aUPzvMTrezH6Ycx3c+HOKYCcNGybJZSCJq/fd7Qa8uuAKtdIkUQtQiEKERhAmE5lMMJhP8OkDOa2g==";
const archiveBytes = 147_077_955;
const vendor = "package/vendor/aarch64-apple-darwin";
const run = promisify(execFile);

export const codexDirectory = (profile: string): string => join(profile, "codex", version);

export class CodexInstallError extends Error {
  constructor(readonly reason: "downloadFailed" | "verificationFailed" | "installFailed") {
    super(reason);
  }
}

export async function installCodex(directory: string, signal: AbortSignal, progress: (percent: number) => void): Promise<void> {
  const parent = join(directory, "..");
  await mkdir(parent, { recursive: true, mode: 0o700 });
  const staging = await mkdtemp(join(parent, ".install-"));
  try {
    const archive = join(staging, "codex.tgz");
    const unpacked = join(staging, "unpacked");
    const hash = createHash("sha512");
    let bytes = 0;
    try {
      const response = await fetch(`https://registry.npmjs.org/@openai/codex/-/codex-${version}.tgz`, { signal, redirect: "error" });
      if (!response.ok || !response.body) throw new CodexInstallError("downloadFailed");
      const reader = response.body.getReader();
      try {
        await pipeline(async function* () {
          for (;;) {
            const { value: chunk, done } = await reader.read();
            if (done) break;
            bytes += chunk.byteLength;
            if (bytes > archiveBytes) throw new CodexInstallError("verificationFailed");
            hash.update(chunk);
            progress(Math.min(99, Math.floor(bytes * 100 / archiveBytes)));
            yield chunk;
          }
        }, createWriteStream(archive, { mode: 0o600 }), { signal });
      } finally {
        await reader.cancel().catch(() => undefined);
      }
    } catch (error) {
      if (error instanceof CodexInstallError) throw error;
      throw new CodexInstallError("downloadFailed");
    }
    const key = { key: Buffer.from(registryKey, "base64"), format: "der", type: "spki" } as const;
    if (bytes !== archiveBytes || `sha512-${hash.digest("base64")}` !== integrity ||
        !verify("sha256", Buffer.from(`@openai/codex@${version}:${integrity}`), key, Buffer.from(signature, "base64"))) {
      throw new CodexInstallError("verificationFailed");
    }
    progress(100);
    await mkdir(unpacked, { mode: 0o700 });
    await run("/usr/bin/tar", ["-xzf", archive, "-C", unpacked, "--strip-components", "3", vendor], { signal });
    await run(join(unpacked, "bin", "codex"), ["--version"], { signal, timeout: 15_000 });
    signal.throwIfAborted();
    try {
      await rename(unpacked, directory);
    } catch (error) {
      if (!(error instanceof Error) || !("code" in error) || (error.code !== "EEXIST" && error.code !== "ENOTEMPTY")) throw error;
      await access(join(directory, "bin", "codex"), constants.X_OK);
    }
  } finally {
    await rm(staging, { recursive: true, force: true });
  }
}
