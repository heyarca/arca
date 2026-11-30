import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { createRef } from "react";
import type { RefObject } from "react";
import { EmojiReactionBar } from "../components/EmojiReactionBar";
import { GestureBadge } from "../components/GestureBadge";
import { HighlightBar } from "../components/HighlightBar";
import {
  ARCA_STATUS_EMOJI,
  BRAIN_LABELS,
  REACTION_EMOJI,
  REACTION_LABELS,
  STATUS_LABELS,
  MockBrainData,
  buildHighlightRequestFor,
  buildReactionRequest,
  createSyntheticBrain,
  highlightByteRange,
} from "../data/brain";
import type { ArcaStatus, HighlightAction, HighlightSelection, MessageRef } from "../data/brain";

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

  const brain = createSyntheticBrain();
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
  const receipt = await brain.dispatchGesture(request);
  expect(receipt.status).toBe("accepted");
  expect(receipt.memoryRef).toBe("memory-1");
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

it("lists the standard reactions and dispatches add on click", () => {
  const onReact = vi.fn();
  const message: MessageRef = { threadId: "thread-01", messageId: "msg-42", sourceRevision: "3" };
  render(<EmojiReactionBar message={message} onReact={onReact} />);
  const bar = screen.getByRole("toolbar", { name: en("reactionBar") });
  expect(within(bar).getAllByRole("button")).toHaveLength(REACTION_EMOJI.length);
  for (const emoji of REACTION_EMOJI) {
    // Family labels are shared on purpose (📌🧠⭐ all remember); match the glyph.
    expect(reactionButton(bar, emoji).getAttribute("aria-label")).toBe(REACTION_LABELS[emoji].en);
  }
  fireEvent.click(reactionButton(bar, "🧠"));
  expect(onReact).toHaveBeenCalledExactlyOnceWith("🧠", "add", message);

  const request = buildReactionRequest(message, "🧠", "add", { collectionId: "personal-01", commandId: "cmd-r1" });
  expect(request).toMatchObject({
    kind: "reaction", collectionId: "personal-01", commandId: "cmd-r1",
    emoji: "🧠", operation: "add",
    target: { threadId: "thread-01", messageId: "msg-42", sourceRevision: "3" },
  });
});

it("dispatches remove when clicking the active reaction", () => {
  const onReact = vi.fn();
  const message: MessageRef = { threadId: "thread-01", messageId: "msg-42", sourceRevision: "3" };
  render(<EmojiReactionBar message={message} active="📌" onReact={onReact} />);
  const bar = screen.getByRole("toolbar", { name: en("reactionBar") });
  const pinned = reactionButton(bar, "📌");
  expect(pinned.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(pinned);
  expect(onReact).toHaveBeenCalledExactlyOnceWith("📌", "remove", message);
});

it("renders the ARCA status emoji for every state", () => {
  for (const status of Object.keys(ARCA_STATUS_EMOJI) as ArcaStatus[]) {
    const { unmount } = render(<GestureBadge status={status} seq={7} />);
    const badge = screen.getByRole("img", { name: STATUS_LABELS[status].en });
    expect(badge.textContent).toBe(ARCA_STATUS_EMOJI[status]);
    expect(badge.getAttribute("data-seq")).toBe("7");
    unmount();
  }
});

it("deduplicates the same command id and rejects a conflicting body", async () => {
  const brain = new MockBrainData();
  const message: MessageRef = { threadId: "thread-01", messageId: "msg-42", sourceRevision: "3" };
  const request = buildReactionRequest(message, "🧠", "add", { collectionId: "personal-01", commandId: "cmd-1" });
  const first = await brain.dispatchGesture(request);
  expect(first.status).toBe("accepted");
  expect(first.memoryRef).toBeTruthy();
  const replay = await brain.dispatchGesture(request);
  expect(replay).toEqual(first);
  const conflict = await brain.dispatchGesture({ ...request, emoji: "⚡" });
  expect(conflict.status).toBe("rejected");
});

it("attaches run references to execute gestures and memory refs to remember", async () => {
  const brain = new MockBrainData();
  const execute = await brain.dispatchGesture(
    buildHighlightRequestFor("execute", selectionFixture, { collectionId: "personal-01", commandId: "cmd-x" }),
  );
  expect(execute.runId).toBeTruthy();
  expect(execute.memoryRef).toBeUndefined();
  const taste = await brain.dispatchGesture(
    buildHighlightRequestFor("taste", selectionFixture, { collectionId: "personal-01", commandId: "cmd-t" }),
  );
  expect(taste.runId).toBeUndefined();
  expect(taste.memoryRef).toBeUndefined();
});

it("replays gestures as thread annotations", async () => {
  const brain = createSyntheticBrain();
  const message: MessageRef = { threadId: "thread-01", messageId: "msg-42", sourceRevision: "3" };
  await brain.dispatchGesture(buildHighlightRequestFor("remember", selectionFixture, { collectionId: "personal-01", commandId: "cmd-a" }));
  await brain.dispatchGesture(buildReactionRequest(message, "🚀", "add", { collectionId: "personal-01", commandId: "cmd-b" }));
  const annotations = await brain.threadAnnotations("thread-01");
  expect(annotations.highlights).toHaveLength(1);
  expect(annotations.highlights[0]).toMatchObject({ messageId: "msg-42", action: "remember", quote: "기억", startByte: 7, endByte: 13 });
  expect(annotations.reactions).toHaveLength(1);
  expect(annotations.reactions[0]).toMatchObject({ messageId: "msg-42", emoji: "🚀", operation: "add" });
  expect(annotations.statuses.map((row) => row.status)).toEqual(["received", "remembered"]);
  expect((await brain.threadAnnotations("thread-other")).highlights).toHaveLength(0);
});


function reactionButton(bar: HTMLElement, emoji: string): HTMLElement {
  const match = within(bar).getAllByRole("button").find((button) => button.textContent === emoji);
  if (!match) throw new Error(`no reaction button for ${emoji}`);
  return match;
}
