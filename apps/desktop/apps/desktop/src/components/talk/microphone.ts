import { Gate } from "./mic-gate";
import gateSource from "./mic-gate.js?raw";
import workletSource from "./mic.worklet.js?raw";
import type { MicFrame } from "./audio";

type TrackProcessor = new (options: { track: MediaStreamTrack }) => { readable: ReadableStream<AudioData> };

export async function microphone(signal: AbortSignal, receive: (frame: MicFrame) => void, lost: () => void) {
  const audio = { channelCount: 1, latency: 0.04, echoCancellation: false, noiseSuppression: false, autoGainControl: false };
  const stream = await navigator.mediaDevices.getUserMedia({ audio, video: false });
  const track = stream.getAudioTracks()[0];
  let dispose: (() => void) | undefined;
  const close = () => { stream.getTracks().forEach(t => t.stop()); dispose?.(); };
  if (signal.aborted || !track) { close(); return; }
  signal.addEventListener("abort", close, { once: true });
  track.addEventListener("ended", lost, { once: true });
  const Processor = (window as Window & { MediaStreamTrackProcessor?: TrackProcessor }).MediaStreamTrackProcessor;
  let url: string | undefined;
  try {
    if (Processor) {
      const reader = new Processor({ track }).readable.getReader();
      dispose = () => { void reader.cancel().catch(() => {}); };
      const read = async () => {
        let gate: Gate | undefined;
        let rate = 0;
        let scratch = new Float32Array(0);
        while (!signal.aborted) {
          const { value: packet, done } = await reader.read();
          if (done) break;
          try {
            if (!gate || rate !== packet.sampleRate) {
              rate = packet.sampleRate;
              gate = new Gate(rate, receive);
            }
            if (scratch.length !== packet.numberOfFrames) scratch = new Float32Array(packet.numberOfFrames);
            packet.copyTo(scratch, { planeIndex: 0, format: "f32-planar" });
            gate.push(scratch);
          } finally { packet.close(); }
        }
      };
      const ended = () => { reader.releaseLock(); if (!signal.aborted) lost(); };
      void read().then(ended, ended);
    } else {
      const context = new AudioContext({ latencyHint: "playback" });
      dispose = () => { void context.close().catch(() => {}); };
      url = URL.createObjectURL(new Blob([gateSource, "\n", workletSource], { type: "text/javascript" }));
      await context.audioWorklet.addModule(url);
      signal.throwIfAborted();
      const node = new AudioWorkletNode(context, "arca-talk-mic", { numberOfOutputs: 0 });
      node.port.onmessage = ({ data }: MessageEvent<MicFrame>) => { if (!signal.aborted) receive(data); };
      node.onprocessorerror = lost;
      context.createMediaStreamSource(stream).connect(node);
      await context.resume();
    }
    return async (playing: boolean) => {
      if (!signal.aborted) await track.applyConstraints({
        channelCount: 1, echoCancellation: playing, noiseSuppression: playing, autoGainControl: playing,
      });
    };
  } catch (error) {
    if (!signal.aborted) close();
    throw error;
  } finally { if (url) URL.revokeObjectURL(url); }
}
