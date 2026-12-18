import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Composer } from "../components/Composer";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const committed = "한글 입력";
const enter = { key: "Enter", code: "Enter" };

function editor() {
  return screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
}

function input(text: string, field = editor()) {
  fireEvent.input(field, { target: { value: text } });
}

describe("Korean IME composer", () => {
  it("does not intercept a WebKit finishing Enter before compositionend", () => {
    const send = vi.fn();
    render(<Composer onSend={send} />);
    const field = editor();
    fireEvent.compositionStart(field);
    input("한글 입려");
    expect(fireEvent.keyDown(field, { ...enter, isComposing: false, keyCode: 13 })).toBe(true);
    fireEvent.compositionEnd(field);
    input(committed);
    expect(send).not.toHaveBeenCalled();
    fireEvent.keyUp(field, enter);
    expect(fireEvent.keyDown(field, enter)).toBe(false);
    expect(send).toHaveBeenCalledExactlyOnceWith(committed);
    expect(editor()).toBe(field);
    expect(field.value).toBe("");
  });

  it.each([false, true])("fences a finishing Enter after compositionend (Shift=%s), including a rapid next press", (shiftKey) => {
    const send = vi.fn();
    render(<Composer onSend={send} initialDraft="기존 초안" />);
    const field = editor();
    fireEvent.compositionStart(field);
    fireEvent.compositionEnd(field);
    input(committed);
    expect(fireEvent.keyDown(field, { ...enter, shiftKey, isComposing: false, keyCode: 13 })).toBe(true);
    expect(send).not.toHaveBeenCalled();
    fireEvent.keyUp(field, enter);
    fireEvent.keyDown(field, enter);
    expect(send).toHaveBeenCalledExactlyOnceWith(committed);
  });

  it("lets an IME-processed key precede compositionstart and does not require React composition state for a native event", () => {
    const send = vi.fn();
    render(<Composer onSend={send} initialDraft={committed} />);
    const field = editor();
    expect(fireEvent.keyDown(field, { ...enter, keyCode: 229 })).toBe(true);
    expect(fireEvent.keyDown(field, { ...enter, isComposing: true, shiftKey: true })).toBe(true);
    expect(send).not.toHaveBeenCalled();
  });

  it("clears the boundary at the next frame for non-keyboard composition commits", async () => {
    vi.useFakeTimers();
    const send = vi.fn();
    render(<Composer onSend={send} />);
    const field = editor();
    fireEvent.compositionStart(field);
    fireEvent.compositionEnd(field);
    input(committed);
    await act(async () => { vi.advanceTimersToNextFrame(); });
    fireEvent.keyDown(field, enter);
    expect(send).toHaveBeenCalledExactlyOnceWith(committed);
  });

  it("ignores a held Enter and lets Shift+Enter insert a newline outside composition", async () => {
    const send = vi.fn();
    const user = userEvent.setup();
    render(<Composer onSend={send} />);
    const field = editor();
    await user.click(field);
    await user.type(field, "One");
    fireEvent.compositionStart(field);
    fireEvent.keyDown(field, { ...enter, repeat: true });
    fireEvent.compositionEnd(field);
    fireEvent.keyUp(field, enter);
    fireEvent.keyDown(field, { ...enter, repeat: true });
    expect(send).not.toHaveBeenCalled();
    await user.keyboard("{Shift>}{Enter}{/Shift}Two");
    expect(field.value).toBe("One\nTwo");
    await user.keyboard("{Enter}");
    expect(send).toHaveBeenCalledExactlyOnceWith("One\nTwo");
  });

  it("does not share composition state between editors and always supports explicit Send", () => {
    const sendFirst = vi.fn();
    const sendSecond = vi.fn();
    render(<><Composer onSend={sendFirst} initialDraft={committed} /><Composer onSend={sendSecond} initialDraft="Second draft" /></>);
    const [first, second] = screen.getAllByRole("textbox");
    const [send] = screen.getAllByRole("button", { name: labels.send });
    fireEvent.compositionStart(first!);
    fireEvent.keyDown(second!, enter);
    expect(sendSecond).toHaveBeenCalledExactlyOnceWith("Second draft");
    expect(sendFirst).not.toHaveBeenCalled();
    fireEvent.compositionEnd(first!);
    fireEvent.click(send!);
    expect(sendFirst).toHaveBeenCalledExactlyOnceWith(committed);
  });
});

it("retains the draft when the caller refuses it during validation", () => {
  const send = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true);
  render(<Composer onSend={send} initialDraft="Keep this draft" />);
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  expect(editor().value).toBe("Keep this draft");
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  expect(editor().value).toBe("");
  expect(send).toHaveBeenNthCalledWith(2, "Keep this draft");
});

it("does not clear a new edit even if it matches the submitted draft again", async () => {
  let accept!: (value: boolean) => void;
  const sent = new Promise<boolean>(resolve => { accept = resolve; });
  const send = vi.fn(() => sent);
  render(<Composer onSend={send} initialDraft="who are you" />);
  const field = editor();
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  expect(send).toHaveBeenCalledTimes(1);
  input("next thought", field);
  input("who are you", field);
  await act(async () => { accept(true); await sent; });
  expect(field.value).toBe("who are you");
});
