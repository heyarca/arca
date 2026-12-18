import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Composer } from "../components/Composer";
import { AttachMenu } from "../components/AttachMenu";
import { catalogs } from "../strings/catalog";

const t = catalogs.en;
const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: t.talkToArca });

it("grows the writing row with multiline input and keeps tools in a separate lower row", () => {
  render(<Composer onSend={vi.fn()} leading={<AttachMenu />} trailing={<button type="button">Record</button>} />);
  const textarea = field();
  Object.defineProperty(textarea, "scrollHeight", { configurable: true, get: () => 84 });
  fireEvent.input(textarea, { target: { value: "first\nsecond\nthird" } });
  expect(textarea.style.height).toBe("84px");
  expect(textarea.closest(".composer-writing-row")).toBeTruthy();
  const tools = textarea.closest(".composer")!.querySelector(".composer-tools");
  expect(tools).toBeTruthy();
  expect(within(tools as HTMLElement).getByRole("button", { name: t.attachMenu })).toBeTruthy();
  expect(within(tools as HTMLElement).getByRole("button", { name: "Record" })).toBeTruthy();
});

it("keeps one Send control and a separate Stop task while a turn runs", () => {
  const send = vi.fn();
  const stop = vi.fn();
  const view = render(<Composer onSend={send} />);
  expect(screen.getByRole("button", { name: t.send })).toBeTruthy();
  expect(screen.queryByRole("button", { name: t.chatStopTask })).toBeNull();
  view.rerender(<Composer onSend={send} followUp stop={stop} />);
  fireEvent.input(field(), { target: { value: "now" } });
  expect(screen.queryByRole("button", { name: t.queueSend })).toBeNull();
  expect(screen.queryByRole("button", { name: t.queueSendNow })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: t.send }));
  expect(send).toHaveBeenCalledExactlyOnceWith("now");
  fireEvent.click(screen.getByRole("button", { name: t.chatStopTask }));
  expect(stop).toHaveBeenCalledOnce();
});

it("keeps an async accepted draft after the user edits away and returns to the same text", async () => {
  let accept!: (accepted: boolean) => void;
  const send = vi.fn(() => new Promise<boolean>((resolve) => { accept = resolve; }));
  render(<Composer onSend={send} initialDraft="Original" />);
  fireEvent.click(screen.getByRole("button", { name: t.send }));
  fireEvent.input(field(), { target: { value: "Changed" } });
  fireEvent.input(field(), { target: { value: "Original" } });
  await act(async () => accept(true));
  expect(field().value).toBe("Original");
});

it("keeps Send usable when the transport supports follow-ups without Stop", () => {
  const send = vi.fn();
  render(<Composer onSend={send} followUp initialDraft="Follow up" />);
  expect(screen.queryByRole("button", { name: t.chatStopTask })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: t.send }));
  expect(send).toHaveBeenCalledExactlyOnceWith("Follow up");
});

it("keeps Stop task visible without follow-up support and hides unavailable Send", () => {
  const stop = vi.fn();
  render(<Composer onSend={vi.fn()} disabled stop={stop} initialDraft="Cannot queue" />);
  expect(screen.getByRole("button", { name: t.chatStopTask })).toBeTruthy();
  expect(screen.queryByRole("button", { name: t.send })).toBeNull();
  expect(screen.queryByRole("button", { name: t.queueSend })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: t.chatStopTask }));
  expect(stop).toHaveBeenCalledOnce();
});

it("does not send when opening the plus menu or committing Korean IME and retains keyboard queue/steer", () => {
  const send = vi.fn();
  render(<Composer onSend={send} followUp stop={vi.fn()} leading={<AttachMenu />} />);
  fireEvent.click(screen.getByRole("button", { name: t.attachMenu }));
  expect(send).not.toHaveBeenCalled();
  const editor = field();
  fireEvent.compositionStart(editor);
  fireEvent.input(editor, { target: { value: "한글" } });
  fireEvent.keyDown(editor, { key: "Enter", keyCode: 229 });
  fireEvent.compositionEnd(editor);
  fireEvent.keyDown(editor, { key: "Enter" });
  expect(send).not.toHaveBeenCalled();
  fireEvent.keyUp(editor, { key: "Enter" });
  fireEvent.keyDown(editor, { key: "Enter", metaKey: true });
  expect(send).toHaveBeenCalledWith("한글", true);
});
