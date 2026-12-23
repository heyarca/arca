// Dictation: what is said lands in the message box as text the person can still change, and nothing sends it.
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Composer } from "../components/Composer";
import { microphone } from "../components/talk/microphone";
import type { TalkServices } from "../components/talk/session";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";

vi.mock("../components/talk/microphone", () => ({ microphone: vi.fn(async () => async () => {}) }));

const labels = catalogs.en;
const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const mic = () => vi.mocked(microphone).mock.lastCall!;
/** `loud` frames of 40 ms with a voice, then `quiet` ones without. */
const say = (loud = 12, quiet = 20) => act(() => {
  for (let i = 0; i < loud + quiet; i++) mic()[1]({ level: i < loud ? .1 : 0, pcm: new Float32Array(640) });
});
type Api = Pick<TalkServices, "prepare" | "recognize">;

function setup(recognize: Api["recognize"], more: { prepare?: Api["prepare"]; onSend?: (text: string) => void; draft?: string; voiceDraft?: string } = {}) {
  const api: Api = { prepare: more.prepare ?? (async () => {}), recognize };
  const box = (voiceDraft?: string) => <LanguageProvider>
    <Composer onSend={more.onSend ?? (() => {})} initialDraft={more.draft} dictate={api} voiceDraft={voiceDraft} /></LanguageProvider>;
  const view = render(box(more.voiceDraft));
  return { ...view, talk: (draft: string) => view.rerender(box(draft)) };
}
const says = (...texts: string[]): Api["recognize"] => vi.fn(async () => ({ text: texts.shift() ?? "", language: "en" }));
const start = async () => { fireEvent.click(button(labels.dictate)); await screen.findByText(labels.talkListening); };

beforeEach(() => { vi.mocked(microphone).mockClear(); });
afterEach(() => { vi.useRealTimers(); });

describe("dictation in the message box", () => {
  it("writes each phrase where the caret is, and leaves sending to the person", async () => {
    const onSend = vi.fn();
    setup(says("compare", "the two plans"), { onSend, draft: "Please for me" });
    field().setSelectionRange(6, 6);
    await start();
    expect(document.activeElement).toBe(field());
    say();
    await waitFor(() => expect(field().value).toBe("Please compare for me"));
    say();
    await waitFor(() => expect(field().value).toBe("Please compare the two plans for me"));
    fireEvent.click(button(labels.dictateStop));
    expect(mic()[0].aborted).toBe(true);
    expect(button(labels.dictate).getAttribute("aria-pressed")).toBe("false");
    expect(onSend).not.toHaveBeenCalled();
    fireEvent.click(button(labels.send));
    expect(onSend).toHaveBeenCalledExactlyOnceWith("Please compare the two plans for me");
  });

  it("keeps the last words when it ends in the middle of them, and Send waits until they can be read", async () => {
    const onSend = vi.fn();
    let hear!: (text: string) => void;
    setup(() => new Promise((resolve) => { hear = (text) => resolve({ text, language: "en" }); }), { onSend, draft: "Note:" });
    field().setSelectionRange(5, 5);
    await start();
    say(12, 0);
    fireEvent.click(button(labels.send));
    expect(mic()[0].aborted).toBe(true);
    expect(await screen.findByText(labels.dictateWriting)).toBeTruthy();
    fireEvent.click(button(labels.send));
    expect(onSend).not.toHaveBeenCalled();
    await act(async () => hear("call Dana"));
    expect(field().value).toBe("Note: call Dana");
    fireEvent.click(button(labels.send));
    expect(onSend).toHaveBeenCalledExactlyOnceWith("Note: call Dana");
  });

  it("listens while the speech model still loads, and says that it may be a download", async () => {
    vi.useFakeTimers();
    let ready!: () => void;
    const recognize = says("hello");
    setup(recognize, { prepare: () => new Promise((resolve) => { ready = resolve; }) });
    await act(async () => { fireEvent.click(button(labels.dictate)); });
    expect(screen.getByText(labels.talkListening)).toBeTruthy();
    expect(screen.queryByText(labels.dictatePreparing)).toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(3_000));
    expect(screen.getByText(labels.dictatePreparing)).toBeTruthy();
    say();
    expect(recognize).not.toHaveBeenCalled();
    await act(async () => ready());
    expect(screen.queryByText(labels.dictatePreparing)).toBeNull();
    expect(field().value).toBe("hello");
  });

  it("turns a forgotten microphone off, and ends with Escape", async () => {
    vi.useFakeTimers();
    setup(says());
    await act(async () => { fireEvent.click(button(labels.dictate)); });
    await act(() => vi.advanceTimersByTimeAsync(59_000));
    say(12, 0);
    await act(() => vi.advanceTimersByTimeAsync(59_000));
    expect(mic()[0].aborted).toBe(false);
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    expect(mic()[0].aborted).toBe(true);
    await act(async () => { fireEvent.click(button(labels.dictate)); });
    expect(mic()[0].aborted).toBe(false);
    fireEvent.keyDown(field(), { key: "Escape" });
    expect(mic()[0].aborted).toBe(true);
  });

  it("hears no words in a click, and cuts a long stretch before the model's limit", async () => {
    const recognize = vi.fn<Api["recognize"]>(async () => ({ text: "", language: "en" }));
    setup(recognize);
    await start();
    say(3, 20);
    expect(recognize).not.toHaveBeenCalled();
    say(1_000, 20);
    await waitFor(() => expect(recognize).toHaveBeenCalledTimes(3));
    const seconds = recognize.mock.calls.map(([audio]) => (audio.size - 44) / 32_000);
    expect(Math.max(...seconds)).toBeLessThan(16);
    // Nothing between two cuts is lost: 40 seconds of voice and the pause that ended them.
    expect(seconds.reduce((a, b) => a + b)).toBeGreaterThan(40);
  });

  it("waits for a syllable that is being typed", async () => {
    setup(says("안녕"));
    await start();
    fireEvent.compositionStart(field());
    fireEvent.input(field(), { target: { value: "하" } });
    say();
    await act(async () => { await Promise.resolve(); });
    expect(field().value).toBe("하");
    fireEvent.compositionEnd(field());
    await waitFor(() => expect(field().value).toBe("하 안녕"));
  });

  it("says what went wrong: no microphone, or no speech model", async () => {
    vi.mocked(microphone).mockRejectedValueOnce(new Error("NotAllowedError"));
    const { unmount } = setup(says());
    fireEvent.click(button(labels.dictate));
    expect((await screen.findByRole("alert")).textContent).toBe(labels.dictateMicError);
    expect(button(labels.dictate)).toBeTruthy();
    unmount();

    setup(says(), { prepare: async () => { throw new Error("download failed"); }, draft: "Kept" });
    fireEvent.click(button(labels.dictate));
    expect((await screen.findByRole("alert")).textContent).toBe(labels.dictateError);
    expect(field().value).toBe("Kept");
    // The next message takes the notice away.
    fireEvent.click(button(labels.send));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("keeps what was said when the microphone is unplugged, and gives it to Talk when that starts", async () => {
    const { talk } = setup(says("first", "second"));
    await start();
    say(12, 0);
    act(() => mic()[2]());
    expect(screen.getByRole("alert").textContent).toBe(labels.dictateMicError);
    await waitFor(() => expect(field().value).toBe("first"));
    await start();
    expect(screen.queryByRole("alert")).toBeNull();
    talk("");
    expect(mic()[0].aborted).toBe(true);
    expect(button(labels.dictate).disabled).toBe(true);
  });

  it("is not there without speech recognition, and stops with the chat it was in", async () => {
    const { unmount } = render(<LanguageProvider><Composer onSend={() => {}} /></LanguageProvider>);
    expect(screen.queryByRole("button", { name: labels.dictate })).toBeNull();
    unmount();
    const other = setup(says());
    await start();
    other.unmount();
    expect(mic()[0].aborted).toBe(true);
  });
});
