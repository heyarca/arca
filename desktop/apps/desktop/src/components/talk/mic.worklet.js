class Microphone extends AudioWorkletProcessor {
  buffer = new Float32Array(640);
  index = 0;
  energy = 0;
  process(inputs) {
    for (const value of inputs[0]?.[0] ?? []) {
      this.buffer[this.index++] = value;
      this.energy += value * value;
      if (this.index === this.buffer.length) {
        this.port.postMessage({ pcm: this.buffer, level: Math.sqrt(this.energy / this.index) }, [this.buffer.buffer]);
        this.buffer = new Float32Array(640);
        this.index = 0;
        this.energy = 0;
      }
    }
    return true;
  }
}
registerProcessor("arca-talk-mic", Microphone);
