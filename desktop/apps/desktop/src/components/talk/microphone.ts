import worklet from "./mic.worklet.js?raw";
import { sampleRate, type MicFrame } from "./audio";

export async function microphone(signal: AbortSignal, receive: (frame: MicFrame) => void, lost: () => void) {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    video: false,
  });
  const tracks = stream.getTracks();
  if (signal.aborted) { tracks.forEach(t => t.stop()); return; }
  const context = new AudioContext({ sampleRate });
  const url = URL.createObjectURL(new Blob([worklet], { type: "text/javascript" }));
  const close = () => { tracks.forEach(t => t.stop()); void context.close().catch(() => {}); };
  signal.addEventListener("abort", close, { once: true });
  try {
    await context.audioWorklet.addModule(url);
    signal.throwIfAborted();
    const node = new AudioWorkletNode(context, "arca-talk-mic");
    node.port.onmessage = (event: MessageEvent<MicFrame>) => { if (!signal.aborted) receive(event.data); };
    node.onprocessorerror = lost;
    tracks.forEach(t => t.addEventListener("ended", lost, { once: true }));
    context.createMediaStreamSource(stream).connect(node);
    // The processor only emits messages. Its zero-filled output keeps the graph active.
    node.connect(context.destination);
    await context.resume();
  } catch (error) {
    if (!signal.aborted) close();
    throw error;
  } finally { URL.revokeObjectURL(url); }
}
