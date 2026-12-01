import { VoiceActivity, wav, type MicFrame } from "./audio";
import { Sentences } from "./sentences";

import type { ChatSelection } from "../../data/contract";

export type TalkPhase = "preparing" | "listening" | "thinking" | "speaking";
export interface TalkServices {
  prepare(signal: AbortSignal): Promise<void>;
  openChat?(selection?: ChatSelection): Promise<{ id: string }>;
  closeChat?(id: string): Promise<void>;
  voiceTurn?(id: string, text: string, delta: (text: string) => void, summaryLanguage?: string): Promise<"done" | "work">;
  recognize(audio: File, signal: AbortSignal): Promise<{ text: string; language: string }>;
  speak(text: string, language: string): Promise<void>;
  stopVoice(): Promise<void>;
  onSpeaking(listener: () => void): () => void;
}
export interface TalkView {
  phase(value: TalkPhase): void;
  level(value: number): void;
  draft(value: string): void;
  error(reason: "voice" | "mic" | "provider" | "timeout"): void;
  send(text: string, delta: (text: string) => void): Promise<boolean>;
  interrupt(): void;
}

// One active microphone, one decoder request, and one ordered queue per reply.
export class TalkSession {
  readonly lifetime = new AbortController();
  private vad = new VoiceActivity();
  private turn = 0;
  private receiving = false;
  private pendingReply = false;
  private notices: { language: string; text: () => Promise<string> }[] = [];
  private responding = false;
  private buffer: Float32Array[] = [];
  private samples = 0;
  private committed = "";
  private quietFrames = 0;
  private tailRevision = -1;
  private language = "en";
  private voiceRevision = 0;
  private partial: { revision: number; text: string; language: string } | null = null;
  private decoding: Promise<void> = Promise.resolve();
  private decodingCount = 0;
  private sending: Promise<unknown> = Promise.resolve();
  microphonePlayback?: (playing: boolean) => Promise<void>;
  private disposeSpeaking: () => void;

  constructor(private api: TalkServices, private view: TalkView) {
    this.disposeSpeaking = api.onSpeaking(() => {
      if (this.responding && !this.lifetime.signal.aborted) this.view.phase("speaking");
    });
  }

  get turnNumber() { return this.turn; }

  notify(language: string, text: () => Promise<string>) {
    if (this.lifetime.signal.aborted) return;
    this.notices.push({ language, text });
    void this.readNotices();
  }

  private async readNotices() {
    if (this.lifetime.signal.aborted || this.receiving || this.responding || this.pendingReply) return;
    const notice = this.notices.shift();
    if (!notice) return;
    const turn = this.turn;
    const current = () => turn === this.turn && !this.lifetime.signal.aborted;
    this.responding = true;
    try {
      const summary = notice.text();
      // Serialize the summary request with the next voice turn during barge-in.
      this.sending = summary.catch(() => false);
      const text = await summary;
      if (!current()) {
        if (!this.lifetime.signal.aborted) this.notices.unshift({ ...notice, text: async () => text });
        return;
      }
      await this.microphonePlayback?.(true);
      if (current()) await this.api.speak(text, notice.language);
      if (current()) await this.microphonePlayback?.(false);
    } catch { if (current()) this.fail("voice"); }
    if (!current()) return;
    this.responding = false;
    this.view.phase("listening");
    void this.readNotices();
  }

  get replyLanguage() { return this.language; }

  close() {
    if (this.lifetime.signal.aborted) return;
    this.lifetime.abort();
    this.disposeSpeaking();
    void this.api.stopVoice().catch(() => {});
    this.buffer = [];
    this.view.draft("");
  }

  fail(reason: "voice" | "mic" | "provider" | "timeout") {
    if (this.lifetime.signal.aborted) return;
    this.close();
    this.view.error(reason);
  }

  frame = (frame: MicFrame) => {
    if (this.lifetime.signal.aborted) return;
    this.view.level(frame.level);
    const event = this.vad.push(frame);
    if (event.start) {
      this.turn++;
      this.pendingReply = true;
      this.partial = null;
      if (this.responding) {
        this.responding = false;
        void this.api.stopVoice().catch(() => {});
        void this.microphonePlayback?.(false).catch(() => {});
        this.view.interrupt();
      }
      this.receiving = true;
      this.committed = "";
      this.buffer = [];
      this.samples = 0;
      this.view.draft("");
      this.view.phase("listening");
    }
    if (!this.receiving) return;
    if (event.voiced) this.voiceRevision++;
    this.quietFrames = event.voiced ? 0 : this.quietFrames + 1;
    for (const pcm of event.frames) { this.buffer.push(pcm); this.samples += pcm.length; }
    if (event.end) {
      this.receiving = false;
      this.view.phase("thinking");
      this.decode("final");
    } else if (this.samples >= 16000 * 12) {
      this.decode("segment");
    } else if (this.quietFrames >= 2 && this.decodingCount === 0 && this.tailRevision !== this.voiceRevision &&
        this.partial?.revision !== this.voiceRevision && this.samples >= 4800) {
      // Decode during the endpoint silence. A resumed word invalidates this revision.
      this.tailRevision = this.voiceRevision;
      this.decode("partial");
    } else if (this.decodingCount === 0 && event.voiced && this.samples >= 16000 && (this.samples - 16000) % 64000 < frame.pcm.length) {
      this.decode("partial");
    }
  };

  private decode(kind: "partial" | "segment" | "final") {
    const id = this.turn;
    const revision = this.voiceRevision;
    const frames = this.buffer.slice();
    if (kind !== "partial") { this.buffer = []; this.samples = 0; }
    this.decodingCount++;
    const current = () => id === this.turn && !this.lifetime.signal.aborted;
    this.decoding = this.decoding.then(async () => {
      if (!current() || (kind === "partial" && !this.receiving)) return;
      // Trailing silence adds no words. The last partial may already cover every voiced frame.
      const cached = this.partial?.revision === revision ? this.partial : null;
      const result = (kind === "final" && cached?.text ? cached : null) ??
        await this.api.recognize(wav(frames), this.lifetime.signal);
      if (!current()) return;
      const text = [this.committed, result.text.trim()].filter(Boolean).join(" ");
      if (result.language) this.language = result.language;
      this.view.draft(text);
      if (kind === "partial") this.partial = { revision, ...result };
      if (kind === "segment") { this.committed = text; this.partial = null; }
      if (kind === "final") {
        if (text) void this.reply(id, text);
        else { this.pendingReply = false; this.view.phase("listening"); void this.readNotices(); }
      }
    }).catch(() => { if (current()) this.fail("voice"); }).finally(() => { this.decodingCount--; });
  }

  private async reply(id: number, text: string) {
    const current = () => id === this.turn && !this.lifetime.signal.aborted;
    await this.sending;
    if (!current()) return;
    this.responding = true;
    const language = this.language;
    const sentences = new Sentences(language === "ko" ? "자세한 내용은 화면에 표시했어요." : "I've put the details on screen.");
    // Switch on acoustic echo cancellation before playing any reply audio.
    let playback = (this.microphonePlayback?.(true) ?? Promise.resolve()).catch(() => {
      if (current()) this.fail("mic");
    });
    const enqueue = (delta: string, final = false) => {
      if (!current()) return;
      for (const sentence of sentences.push(delta, final)) {
        playback = playback.then(async () => {
          if (current()) await this.api.speak(sentence, language);
        }).catch(() => { if (current()) this.fail("voice"); });
      }
    };
    const send = this.view.send(text, enqueue);
    this.sending = send.catch(() => false);
    const ok = await this.sending;
    if (!current()) return;
    if (!ok) { this.fail("provider"); return; }
    enqueue("", true);
    await playback;
    if (!current()) return;
    this.responding = false;
    await this.microphonePlayback?.(false).catch(() => {});
    if (!current()) return;
    this.pendingReply = false;
    this.view.draft("");
    this.view.phase("listening");
    void this.readNotices();
  }
}
