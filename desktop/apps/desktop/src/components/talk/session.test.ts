import { expect, it, vi } from "vitest";
import { VoiceActivity } from "./audio";
import { Sentences } from "./sentences";
import { TalkSession, type TalkView } from "./session";

const frame = (level: number) => ({ pcm: new Float32Array(640).fill(level), level });
it("retains mic pre-roll, rejects a click, and closes after 720 ms of silence", () => {
  const vad = new VoiceActivity();
  expect(vad.push(frame(0.1)).start).toBe(false);
  expect(vad.push(frame(0)).end).toBe(false);
  vad.push(frame(0.1));
  expect(vad.push(frame(0.1)).frames).toHaveLength(4);
  for (let i = 0; i < 17; i++) expect(vad.push(frame(0)).end).toBe(false);
  expect(vad.push(frame(0)).end).toBe(true);
  expect(vad.push(frame(0)).frames).toEqual([]);
});

it("reads each streamed sentence once, substituting fenced code split across chunks", () => {
  const reader = new Sentences("Details.");
  expect(reader.push("Here's the ")).toEqual([]);
  expect(reader.push("answer.\n``")).toEqual(["Here's the answer."]);
  expect(reader.push("`sh\nlarge output\n`")).toEqual(["Details."]);
  expect(reader.push("``\n끝났습니다.")).toEqual(["끝났습니다."]);
  expect(reader.push("", true)).toEqual([]);
});

it("stops speech on onset, ignores the interrupted stream and sends the next turn", async () => {
  const replies: ((s: string) => void)[] = [];
  const finishes: ((ok: boolean) => void)[] = [];
  const terminal: (() => void)[] = [];
  let playing = () => {};
  const api = {
    prepare: vi.fn(),
    recognize: vi.fn(async () => ({ text: "hello", language: "en" })),
    speak: vi.fn(() => new Promise<void>(resolve => terminal.push(resolve))),
    stopVoice: vi.fn(async () => { terminal.splice(0).forEach(done => done()); }),
    onSpeaking: (fn: () => void) => { playing = fn; return vi.fn(); },
  };
  const view: TalkView = { level: vi.fn(), phase: vi.fn(), draft: vi.fn(), error: vi.fn(), interrupt: vi.fn(),
    send: vi.fn((_text, delta) => { replies.push(delta); return new Promise<boolean>(ok => finishes.push(ok)); }) };
  const session = new TalkSession(api, view);
  function voice() { for (let i = 0; i < 6; i++) session.frame(frame(0.1)); }
  function silence() { for (let i = 0; i < 18; i++) session.frame(frame(0)); }
  voice(); silence();
  await vi.waitFor(() => expect(view.send).toHaveBeenCalledTimes(1));
  replies[0]!("First sentence. Second sentence.");
  await vi.waitFor(() => expect(api.speak).toHaveBeenCalledWith("First sentence.", "en"));
  playing();
  expect(view.phase).toHaveBeenLastCalledWith("speaking");
  voice();
  expect(api.stopVoice).toHaveBeenCalledOnce();
  expect(view.interrupt).toHaveBeenCalledOnce();
  replies[0]!("Obsolete.");
  silence();
  finishes[0]!(false);
  await vi.waitFor(() => expect(view.send).toHaveBeenCalledTimes(2));
  expect(api.speak).toHaveBeenCalledTimes(1);
  session.close();
  replies[1]!("After stop.");
  finishes[1]!(true);
  expect(api.speak).toHaveBeenCalledTimes(1);
});

it("reuses a completed partial when only silence followed it", async () => {
  const recognize = vi.fn(async () => ({ text: "test", language: "en" }));
  const send = vi.fn(async () => true);
  const session = new TalkSession(
    { recognize, prepare: vi.fn(), speak: vi.fn(), stopVoice: async () => {}, onSpeaking: () => () => {} },
    { send, phase: vi.fn(), level: vi.fn(), draft: vi.fn(), interrupt: vi.fn(), error: vi.fn() },
  );
  for (let i = 0; i < 25; i++) session.frame(frame(0.12));
  await vi.waitFor(() => expect(recognize).toHaveBeenCalledOnce());
  for (let i = 0; i < 18; i++) session.frame(frame(0));
  await vi.waitFor(() => expect(send).toHaveBeenCalledOnce());
  expect(recognize).toHaveBeenCalledOnce();
  session.close();
});
