import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { createRef } from "react";
import type { RefObject } from "react";
import { HighlightBar } from "../components/HighlightBar";
import {
  BRAIN_LABELS,
  buildHighlightRequestFor,
  buildReactionRequest,
  highlightByteRange,
} from "../data/brain";
import type { HighlightAction, HighlightSelection, MessageRef } from "../data/brain";

const en = (key: keyof typeof BRAIN_LABELS) => BRAIN_LABELS[key].en;

const selectionFixture: HighlightSelection = {
  threadId: "thread-01",
  messageId: "msg-42",
  sourceRevision: "3",
  text: "안녕 기억 ⚡",
  start: 3,
  end: 5,
  quote: "기억",
};

function selectRange(node: Node, start: number, end: number) {
  const range = document.createRange();
  range.setStart(node, start);
  range.setEnd(node, end);
  const selection = window.getSelection();
  if (!selection) throw new Error("no selection");
  selection.removeAllRanges();
  selection.addRange(range);
}

it("converts UTF-16 offsets to UTF-8 bytes for the gesture contract", () => {
  // RELATIONSHIP-OS.md example: 기억 in "안녕 기억 ⚡" is bytes 7..13.
  expect(highlightByteRange("안녕 기억 ⚡", 3, 5)).toEqual({ startByte: 7, endByte: 13 });
});

it("shows the highlight bar on a message selection and dispatches the action", async () => {
  const onGesture = vi.fn();
  const containerRef = createRef<HTMLDivElement>();
  render(
    <div ref={containerRef}>
      <div
        data-message-id="msg-42"
        data-thread-id="thread-01"
        data-source-revision="3"
        data-message-text="안녕 기억 ⚡"
      >안녕 기억 ⚡</div>
      <HighlightBar container={containerRef as RefObject<HTMLElement | null>} onGesture={onGesture} />
    </div>,
  );
  const message = screen.getByText("안녕 기억 ⚡");
  selectRange(message.firstChild as Node, 3, 5);
  fireEvent.mouseUp(message);

  const bar = screen.getByRole("toolbar", { name: en("highlightBar") });
  expect(within(bar).getAllByRole("button")).toHaveLength(3);
  fireEvent.click(within(bar).getByRole("button", { name: en("highlightRemember") }));

  expect(onGesture).toHaveBeenCalledOnce();
  const [action, selection] = onGesture.mock.calls[0] as [HighlightAction, HighlightSelection];
  expect(action).toBe("remember");
  expect(selection).toEqual(selectionFixture);

  // The selection collapses and the bar leaves the DOM after dispatch.
  await waitFor(() => expect(screen.queryByRole("toolbar", { name: en("highlightBar") })).toBeNull());

  const request = buildHighlightRequestFor(action, selection, { collectionId: "personal-01", commandId: "cmd-01" });
  expect(request).toMatchObject({
    kind: "highlight",
    collectionId: "personal-01",
    commandId: "cmd-01",
    action: "remember",
    target: {
      threadId: "thread-01", messageId: "msg-42", sourceRevision: "3",
      startByte: 7, endByte: 13, quote: "기억",
    },
  });
});

it("hides the bar for selections outside a message and on Escape", () => {
  const onGesture = vi.fn();
  const containerRef = createRef<HTMLDivElement>();
  render(
    <div ref={containerRef}>
      <div data-message-id="msg-1" data-thread-id="thread-01" data-source-revision="1" data-message-text="Body">Body</div>
      <p>Interstitial note</p>
      <HighlightBar container={containerRef as RefObject<HTMLElement | null>} onGesture={onGesture} />
    </div>,
  );
  const paragraph = screen.getByText("Interstitial note");
  selectRange(paragraph.firstChild as Node, 0, 6);
  fireEvent.mouseUp(paragraph);
  expect(screen.queryByRole("toolbar", { name: en("highlightBar") })).toBeNull();

  const message = screen.getByText("Body");
  selectRange(message.firstChild as Node, 0, 4);
  fireEvent.mouseUp(message);
  expect(screen.getByRole("toolbar", { name: en("highlightBar") })).toBeTruthy();

  fireEvent.keyDown(document, { key: "Escape" });
  expect(screen.queryByRole("toolbar", { name: en("highlightBar") })).toBeNull();
  expect(onGesture).not.toHaveBeenCalled();
});

it("still builds the reaction wire request the engine accepts", () => {
  const message: MessageRef = { threadId: "thread-01", messageId: "msg-42", sourceRevision: "3" };
  expect(buildReactionRequest(message, "🧠", "add", { collectionId: "personal-01", commandId: "cmd-r1" })).toMatchObject({
    kind: "reaction", collectionId: "personal-01", commandId: "cmd-r1", emoji: "🧠", operation: "add",
    target: { threadId: "thread-01", messageId: "msg-42", sourceRevision: "3" },
  });
});
