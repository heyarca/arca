// Hold incomplete sentences and fence markers between network deltas.
export class Sentences {
  private buffer = "";
  private fence: string | null = null;
  private started = false;
  private skippingLine = false;
  constructor(private details: string) {}

  push(delta: string, final = false): string[] {
    this.buffer += delta;
    const out: string[] = [];
    while (this.buffer) {
      if (this.fence || this.skippingLine) {
        const end = this.fence ?? "\n";
        const at = this.buffer.indexOf(end);
        if (at < 0) {
          this.buffer = this.fence ? this.buffer.slice(-2) : "";
          break;
        }
        this.buffer = this.buffer.slice(at + end.length);
        this.fence = null;
        this.skippingLine = false;
        continue;
      }
      const marker = /```|~~~/.exec(this.buffer);
      const clause = !this.started && /^.{6,}?(?:[,，;；:](?=\s)|[，；])/u.exec(this.buffer);
      const sentence = /(?:[.!?](?=\s|$)|[。！？]|\n)/u.exec(this.buffer);
      const endAt = Math.min(sentence ? sentence.index + 1 : Infinity, clause ? clause[0].length : Infinity);
      if (marker && marker.index < endAt) {
        this.started = true;
        const intro = this.buffer.slice(0, marker.index).trim();
        if (intro) out.push(intro);
        out.push(this.details);
        this.fence = marker[0];
        this.buffer = this.buffer.slice(marker.index + marker[0].length);
        continue;
      }
      if (!Number.isFinite(endAt) && !final && this.buffer.length <= 450) break;
      const end = Math.min(endAt, this.buffer.length);
      const raw = this.buffer.slice(0, end);
      this.buffer = this.buffer.slice(end);
      if (raw.length > 450 || /^\s*(?:\$ |\{["{]|at \S+ \(|\|.*\|)/u.test(raw)) {
        if (out.at(-1) !== this.details) out.push(this.details);
        this.started = true;
        // A comma or period can occur inside shell output. Skip to the newline.
        this.skippingLine = !raw.endsWith("\n");
      } else {
        const text = raw.replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/[*#`]/g, "").trim();
        if (text) { this.started = true; out.push(text); }
      }
    }
    return out;
  }
}
