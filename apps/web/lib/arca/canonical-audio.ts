import { spawn } from "node:child_process";
import { mkdtemp, open, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { isAbsolute, join } from "node:path";

export const MAX_AUDIO_UPLOAD = 4 * 1024 * 1024;
const SAMPLE_RATE = 16_000;
const SAMPLE_BYTES = 2;
const MAX_PCM = 360 * SAMPLE_RATE * SAMPLE_BYTES;
const DECODE_MS = 12_000;
const FORMAT_ALLOWLIST = "mov,mp3,wav,matroska,webm,ogg,flac,aac";

export class AudioPreflightError extends Error {
  readonly status: 413 | 415 | 503;
  constructor(status: 413 | 415 | 503) {
    super("audio preflight failed");
    this.status = status;
  }
}

type Command = { executable: string; prefix: string[] };
let decoding = false;

/** The operator must supply the pinned binary and Linux's hard-limit launcher. */
export async function normalizeCappedAudio(file: File, signal: AbortSignal) {
  const ffmpeg = process.env.ARCA_FFMPEG_PATH?.trim();
  if (process.platform !== "linux" || !ffmpeg || !isAbsolute(ffmpeg) || decoding) throw new AudioPreflightError(503);
  decoding = true;
  try {
    return await decodeCanonicalAudio(file, signal, {
      executable: "/usr/bin/prlimit",
      prefix: ["--as=536870912", "--cpu=10", "--", ffmpeg],
    });
  } finally {
    decoding = false;
  }
}

export async function decodeCanonicalAudio(file: File, signal: AbortSignal, command: Command,
                                           limits = { wallMs: DECODE_MS, outputBytes: MAX_PCM }) {
  if (!file.size) throw new AudioPreflightError(415);
  if (file.size > MAX_AUDIO_UPLOAD) throw new AudioPreflightError(413);
  if (signal.aborted || !isAbsolute(command.executable)) throw new AudioPreflightError(503);
  const scratch = await mkdtemp(join(tmpdir(), "arca-audio-"));
  try {
    const input = join(scratch, "clip");
    await writeFile(input, Buffer.from(await file.arrayBuffer()), { flag: "wx", mode: 0o600 });
    const handle = await open(input, "r");
    try {
      await rm(input);
      const pcm = await new Promise<Buffer>((resolve, reject) => {
        if (signal.aborted) { reject(new AudioPreflightError(503)); return; }
        const child = spawn(command.executable, [...command.prefix,
          "-nostdin", "-hide_banner", "-loglevel", "error", "-xerror",
          "-max_alloc", "67108864", "-filter_threads", "1", "-threads", "1",
          "-protocol_whitelist", "fd", "-format_whitelist", FORMAT_ALLOWLIST,
          "-fd", "3", "-err_detect", "explode", "-i", "fd:",
          "-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1", "-ar", String(SAMPLE_RATE),
          "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1",
        ], { env: { NODE_ENV: "production" }, stdio: ["ignore", "pipe", "ignore", handle.fd] });
        const portions: Buffer[] = [];
        let bytes = 0;
        let failure: AudioPreflightError | undefined;
        const stop = (status: 413 | 503) => {
          failure ??= new AudioPreflightError(status);
          child.kill("SIGKILL");
        };
        const abort = () => stop(503);
        signal.addEventListener("abort", abort, { once: true });
        const timer = setTimeout(abort, limits.wallMs);
        child.stdout!.on("data", (chunk: Buffer) => {
          if (failure) return;
          bytes += chunk.length;
          if (bytes > limits.outputBytes) { stop(413); return; }
          portions.push(chunk);
        });
        child.once("error", () => { failure ??= new AudioPreflightError(503); });
        child.once("close", (code) => {
          clearTimeout(timer);
          signal.removeEventListener("abort", abort);
          if (failure) reject(failure);
          // prlimit invokes FFmpeg directly. The operator gate separately verifies
          // the executable and CLI support; signals/resource failures are not input errors.
          else if (code == null || code === 126 || code === 127) reject(new AudioPreflightError(503));
          else if (code !== 0 || bytes === 0 || bytes % SAMPLE_BYTES) reject(new AudioPreflightError(415));
          else resolve(Buffer.concat(portions, bytes));
        });
      });
      const header = Buffer.alloc(44);
      header.write("RIFF", 0);
      header.writeUInt32LE(36 + pcm.length, 4);
      header.write("WAVEfmt ", 8);
      header.writeUInt32LE(16, 16);
      header.writeUInt16LE(1, 20);
      header.writeUInt16LE(1, 22);
      header.writeUInt32LE(SAMPLE_RATE, 24);
      header.writeUInt32LE(SAMPLE_RATE * SAMPLE_BYTES, 28);
      header.writeUInt16LE(SAMPLE_BYTES, 32);
      header.writeUInt16LE(16, 34);
      header.write("data", 36);
      header.writeUInt32LE(pcm.length, 40);
      const bytes = Uint8Array.from(Buffer.concat([header, pcm]));
      const duration = pcm.length / SAMPLE_BYTES / SAMPLE_RATE;
      // DB stores float32. Round up by at most one float32 step to avoid
      // admitting more decoded samples than the aggregate allows.
      const bits = new DataView(new ArrayBuffer(4));
      bits.setFloat32(0, duration);
      if (bits.getFloat32(0) < duration) bits.setUint32(0, bits.getUint32(0) + 1);
      return { file: new File([bytes], "clip.wav", { type: "audio/wav" }), seconds: bits.getFloat32(0) };
    } finally {
      await handle.close();
    }
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}
