import { randomUUID } from "node:crypto";
import { lstat, mkdir, realpath, rm } from "node:fs/promises";
import { extname, join } from "node:path";
import type { SwiftImport } from "./legacyArchive";
import { isUUID } from "./legacyArchiveFormat";
import { normalizeSwiftAudio } from "./swiftArchiveAudio";

import { SWIFT_IMPORT_PATH } from "./swiftArchiveRoute";
const AUDIO_LIMIT = 128 * 1024 * 1024;
const AUDIO_FORMATS = new Set([".caf", ".wav", ".m4a", ".aif", ".aiff", ".aac", ".mp3"]);

type PrivateBackend = { state: string; target: { port: number }; bearer: string };

export function importSwiftRecording(backend: () => PrivateBackend | null): SwiftImport {
  return async (lease, input, audio) => {
    if (process.platform !== "darwin") throw new Error("Swift recording migration requires macOS");
    const daemon = backend();
    if (!daemon) throw new Error("The linked desktop Library is not available");
    const audioStage = audio.length ? randomUUID() : undefined;
    let stage: string | undefined;
    const request = JSON.stringify({ ...input, audioStage });
    if (Buffer.byteLength(request) > 8 * 1024 * 1024) throw new Error("This recording is too large to copy into the Library");
    try {
      if (audioStage) {
        if (audio.length > 2 || audio.reduce((sum, track) => sum + track.size, 0) > AUDIO_LIMIT) {
          throw new Error("This recording has too many or oversized audio tracks");
        }
        const root = join(daemon.state, "legacy-meeting-stage");
        await lease.recheck();
        await mkdir(root, { mode: 0o700 }).catch((error: NodeJS.ErrnoException) => { if (error.code !== "EEXIST") throw error; });
        if (!(await lstat(root)).isDirectory() || await realpath(root) !== root) throw new Error("The private audio staging folder changed");
        const target = join(root, audioStage);
        await mkdir(target, { mode: 0o700 });
        stage = target;
        const inputs = [];
        for (const [index, track] of audio.entries()) {
          const extension = extname(track.name).toLowerCase();
          if (!AUDIO_FORMATS.has(extension)) throw new Error("An archived audio track cannot be converted on this Mac");
          const path = join(stage, `source-${index}${extension}`);
          await track.copyTo(path);
          inputs.push({ channel: track.channel, path });
        }
        await normalizeSwiftAudio(inputs, join(stage, "import.wav"), lease.assertCurrent);
      }
      await lease.recheck();
      if (daemon !== backend()) throw new Error("The linked desktop Library changed");
      const response = await fetch(`http://127.0.0.1:${daemon.target.port}${SWIFT_IMPORT_PATH}`, {
        method: "POST", redirect: "error", headers: { Authorization: `Bearer ${daemon.bearer}`, "Content-Type": "application/json" },
        body: request,
      });
      if (!response.ok) throw new Error("Could not save this recording to the Library");
      const result = await response.json() as { id?: unknown; alreadyImported?: unknown };
      if (!isUUID(result.id) || typeof result.alreadyImported !== "boolean") throw new Error("Invalid Library import result");
      await lease.recheck();
      return { id: result.id, alreadyImported: result.alreadyImported, hasAudio: audioStage !== undefined };
    } finally {
      if (stage) await rm(stage, { recursive: true, force: true }).catch(() => {});
    }
  };
}
