// Keep native-rate pre-roll in a fixed ring. A quiet microphone never posts
// PCM to the UI. Only convert frames that the speech detector needs.
export class Gate {
  /** @param {number} rate @param {(frame: { pcm: Float32Array, level: number }) => void} emit */
  constructor(rate, emit) {
    this.size = Math.round(rate * 0.04);
    this.ring = new Float32Array(this.size * 7);
    this.send = emit;
  }
  levels = new Float32Array(7);
  slot = 0;
  available = 0;
  offset = 0;
  energy = 0;
  tail = 0;

  emit(slot) {
    const pcm = new Float32Array(640);
    const start = slot * this.size;
    // Integrate source samples across each output sample's interval. Carry
    // fractional weights for devices whose rate is not a multiple of 16 kHz.
    const scale = this.size / pcm.length;
    for (let i = 0; i < pcm.length; i++) {
      const left = i * scale, right = (i + 1) * scale;
      let sum = 0;
      for (let j = Math.floor(left); j < Math.ceil(right); j++)
        sum += this.ring[start + j] * (Math.min(right, j + 1) - Math.max(left, j));
      pcm[i] = sum / scale;
    }
    this.send({ pcm, level: this.levels[slot] });
  }

  push(input) {
    for (let i = 0; i < input.length;) {
      const count = Math.min(input.length - i, this.size - this.offset);
      const start = this.slot * this.size + this.offset;
      if (count === input.length) this.ring.set(input, start);
      else for (let j = 0; j < count; j++) this.ring[start + j] = input[i + j];
      let energy = 0;
      const end = i + count;
      for (; i < end; i++) energy += input[i] * input[i];
      this.energy += energy;
      this.offset += count;
      if (this.offset < this.size) continue;
      const level = Math.sqrt(this.energy / this.size);
      this.levels[this.slot] = level;
      this.available = Math.min(7, this.available + 1);
      if (this.tail > 0) this.emit(this.slot);
      else if (level > 0.008) {
        for (let n = this.available - 1; n >= 0; n--) this.emit((this.slot + 7 - n) % 7);
      }
      this.tail = level > 0.008 ? 20 : Math.max(0, this.tail - 1);
      this.slot = (this.slot + 1) % 7;
      this.offset = this.energy = 0;
    }
  }
}
