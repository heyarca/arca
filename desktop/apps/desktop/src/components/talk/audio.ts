// Active microphone frames carry 40 ms of mono 16 kHz PCM.
export const sampleRate = 16000;
export type MicFrame = { pcm: Float32Array; level: number };

export class VoiceActivity {
  private preRoll: Float32Array[] = [];
  private active = false;
  private quiet = 0;
  private voiced = 0;
  private floor = 0.002;

  push({ pcm, level }: MicFrame): { start: boolean; frames: Float32Array[]; end: boolean; voiced: boolean } {
    const ms = pcm.length / 16;
    const voice = level > Math.max(0.008, this.floor * (this.active ? 2 : 3.2));
    if (!this.active) {
      this.preRoll.push(pcm);
      if (this.preRoll.length > 7) this.preRoll.shift();
      this.voiced = voice ? this.voiced + ms : 0;
      if (!voice) this.floor += 0.03 * (level - this.floor);
      if (this.voiced < 80) return { start: false, frames: [], end: false, voiced: voice };
      this.active = true;
      this.quiet = 0;
      return { start: true, frames: this.preRoll.splice(0), end: false, voiced: voice };
    }
    this.quiet = voice ? 0 : this.quiet + ms;
    if (voice) this.voiced += ms;
    if (this.quiet < (this.voiced >= 240 ? 480 : 700)) return { start: false, frames: [pcm], end: false, voiced: voice };
    this.active = false;
    this.voiced = 0;
    return { start: false, frames: [pcm], end: true, voiced: false };
  }
}

export function wav(frames: Float32Array[]): File {
  const samples = frames.reduce((n, frame) => n + frame.length, 0);
  const buffer = new ArrayBuffer(44 + samples * 2);
  const view = new DataView(buffer);
  const bytes = new Uint8Array(buffer);
  const label = (offset: number, text: string) => bytes.set(new TextEncoder().encode(text), offset);
  label(0, "RIFF");
  view.setUint32(4, 36 + samples * 2, true);
  label(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  label(36, "data");
  view.setUint32(40, samples * 2, true);
  let offset = 44;
  for (const frame of frames) for (const value of frame) {
    view.setInt16(offset, Math.max(-1, Math.min(1, value)) * (value < 0 ? 32768 : 32767), true);
    offset += 2;
  }
  return new File([buffer], "speech.wav", { type: "audio/wav" });
}
