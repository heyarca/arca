import type { LocalMeeting, LocalMeetingAudio, LocalMeetings } from "../src/data/localMeetings";

const SAMPLE_RATE = 8_000;
const CHANNELS = 2;
const DURATION = 16;
const BIN_COUNT = 96;
const SAMPLE_BYTES = 2;
const WAV_HEADER_BYTES = 44;
const MIC_RANGES = [{ start: 0, end: DURATION }];
const SYSTEM_RANGES = [{ start: 0, end: 5 }, { start: 12, end: 14 }];

// Generate stereo PCM and peak bins from the same samples. The left channel
// covers the full timeline; the right channel has a gap so seek can be tested.
export function recordingAudio(): LocalMeetingAudio {
  const dataSize = DURATION * SAMPLE_RATE * CHANNELS * SAMPLE_BYTES;
  const bytes = new Uint8Array(WAV_HEADER_BYTES + dataSize);
  const wav = new DataView(bytes.buffer);
  const four = (offset: number, text: string) => bytes.set(new TextEncoder().encode(text), offset);
  four(0, "RIFF"); wav.setUint32(4, 36 + dataSize, true); four(8, "WAVE"); four(12, "fmt ");
  wav.setUint32(16, 16, true); wav.setUint16(20, 1, true); wav.setUint16(22, CHANNELS, true);
  wav.setUint32(24, SAMPLE_RATE, true); wav.setUint32(28, SAMPLE_RATE * CHANNELS * SAMPLE_BYTES, true);
  wav.setUint16(32, CHANNELS * SAMPLE_BYTES, true); wav.setUint16(34, SAMPLE_BYTES * 8, true);
  four(36, "data"); wav.setUint32(40, dataSize, true);
  const peaks = new Array<number>(BIN_COUNT).fill(0);
  const frames = DURATION * SAMPLE_RATE;
  for (let frame = 0; frame < frames; frame++) {
    const second = frame / SAMPLE_RATE;
    const envelope = 0.08 + 0.5 * Math.abs(Math.sin(1.1 * second) * Math.cos(0.53 * second));
    const mic = Math.round(Math.sin(2 * Math.PI * 330 * second) * envelope * 32767);
    const system = SYSTEM_RANGES.some(({ start, end }) => start <= second && second < end)
      ? Math.round(Math.sin(2 * Math.PI * 440 * second) * envelope * 24_000) : 0;
    const offset = WAV_HEADER_BYTES + frame * CHANNELS * SAMPLE_BYTES;
    wav.setInt16(offset, mic, true); wav.setInt16(offset + SAMPLE_BYTES, system, true);
    const bin = Math.floor(frame * BIN_COUNT / frames);
    peaks[bin] = Math.max(peaks[bin] ?? 0, Math.abs(mic), Math.abs(system));
  }
  const highest = Math.max(...peaks);
  return {
    url: URL.createObjectURL(new Blob([bytes], { type: "audio/wav" })),
    durationSeconds: DURATION,
    channelRangesSeconds: { mic: MIC_RANGES, system: SYSTEM_RANGES },
    peaks: peaks.map((value) => value / highest),
  };
}

export function recordingAudioFixture(at: number) {
  const meeting: LocalMeeting & { fixtureTitle: string } = {
    id: "audio-with-failed-notes", fixtureTitle: "Synthetic recording with failed notes", createdAt: at,
    durationMs: DURATION * 1000, phase: "failed", provider: null, model: null,
    transcriptionMs: 0, notesMs: 0, error: "Synthetic note generation error", notes: null,
    segments: [
      { startMs: 2_000, endMs: 3_000, channel: "mic", text: "First local microphone fragment." },
      { startMs: 4_000, endMs: 5_000, channel: "system", text: "Both sources are present here." },
      { startMs: 8_000, endMs: 9_000, channel: "system", text: "System audio is missing at this timestamp." },
      { startMs: 13_000, endMs: 14_000, channel: "system", text: "System audio is available again." },
    ],
  };
  const audio = recordingAudio();
  const rows = [
    meeting,
    { ...meeting, id: "audio-absent", fixtureTitle: "Synthetic recording without audio" },
    { ...meeting, id: "audio-without-peaks", fixtureTitle: "Synthetic recording without waveform" },
  ];
  const getAudio: LocalMeetings["getAudio"] = async (id) => {
    if (id === meeting.id) return audio;
    if (id === "audio-without-peaks") return { ...audio, peaks: [] };
    return null;
  };
  return { rows, getAudio };
}
