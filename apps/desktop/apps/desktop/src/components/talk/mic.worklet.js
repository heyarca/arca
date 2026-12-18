/* global AudioWorkletProcessor, Gate, sampleRate, registerProcessor */
class Microphone extends AudioWorkletProcessor {
  gate = new Gate(sampleRate, frame => this.port.postMessage(frame, [frame.pcm.buffer]));
  process(inputs) {
    const input = inputs[0]?.[0];
    if (input) this.gate.push(input);
    return true;
  }
}
registerProcessor("arca-talk-mic", Microphone);
