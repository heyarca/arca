import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import type { ChatMessage, ChatThread } from "../data/contract";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const threads: ChatThread[] = [
  { id: "one", title: "Project notes", createdAt: "2026-11-26T13:08:00Z", updatedAt: "2026-11-26T13:08:00Z",
    messages: [{ id: "m1", role: "assistant", markdown: "Recorded decisions", createdAt: "2026-11-26T13:08:00Z" }] },
  { id: "two", title: "Weekend plan", createdAt: "2026-11-26T13:08:00Z", updatedAt: "2026-11-26T13:08:00Z", messages: [] },
];

it("keeps the welcome and history structure with sending available", async () => {
  render(<LanguageProvider><Chat data={fixtureData()} /></LanguageProvider>);
  expect(await screen.findByText(labels.emptyChats)).toBeTruthy();
  expect(screen.getByRole("region", { name: labels.recentChats })).toBeTruthy();
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  expect(editor.disabled).toBe(false);
  expect(screen.getByRole("button", { name: labels.characterEditorOpen })).toBeTruthy();
});

it("sends a message, streams the reply, and lists the thread in the history", async () => {
  const history: ChatThread[] = [];
  const streamed: string[] = [];
  const data = fixtureData({
    listChatThreads: async () => [...history],
    createChatThread: async () => ({ id: "new-thread", title: "", createdAt: "2026-11-30T09:00:00Z", updatedAt: "2026-11-30T09:00:00Z", messages: [] }),
    sendChatMessage: async (threadId, text, onDelta) => {
      // Two deltas stream before the reply settles, like the native channel.
      onDelta("첫");
      onDelta(" 답장이에요");
      streamed.push(...["첫", " 답장이에요"]);
      const messages = [
        { id: "u1", role: "user" as const, markdown: text, createdAt: "2026-11-30T09:00:00Z" },
        { id: "a1", role: "assistant" as const, markdown: "첫 답장이에요", createdAt: "2026-11-30T09:00:01Z" },
      ];
      history.push({ id: threadId, title: text, createdAt: "2026-11-30T09:00:00Z", updatedAt: "2026-11-30T09:00:01Z", messages });
      return { id: "a1", role: "assistant", markdown: "첫 답장이에요", createdAt: "2026-11-30T09:00:01Z" };
    },
    readChatThread: async (threadId) => history.find(({ id }) => id === threadId)
      ?? { id: threadId, title: "", createdAt: "2026-11-30T09:00:00Z", updatedAt: "2026-11-30T09:00:00Z", messages: [] },
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  const editor = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  fireEvent.input(editor, { target: { value: "안녕" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  // The stored user message renders and the streamed reply lands in the thread.
  expect((await screen.findAllByText("안녕")).length).toBeGreaterThan(0);
  expect(await screen.findByText("첫 답장이에요")).toBeTruthy();
  expect(streamed).toEqual(["첫", " 답장이에요"]);
  // The reply lands in the stored thread view.
  const article = screen.getByRole("article");
  expect(within(article).getByText("첫 답장이에요")).toBeTruthy();
  // The history reload lists the new thread by its first message.
  expect(await screen.findByRole("button", { name: "안녕" })).toBeTruthy();
  // The composer accepts the next message again.
  expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca }).disabled).toBe(false);
});

it("does not render an unchanged message when a reply streams", async () => {
  const oldMessage = { ...threads[0]!.messages[0]!, get markdown() { return "Recorded decisions"; } };
  const readMarkdown = vi.spyOn(oldMessage, "markdown", "get");
  const thread = { ...threads[0]!, messages: [oldMessage] };
  let emit!: (delta: string) => void;
  let finish!: (reply: ChatMessage) => void;
  const reply: ChatMessage = { ...oldMessage, id: "reply", markdown: "Final reply" };
  const data = fixtureData({
    listChatThreads: async () => [{ ...thread, messages: [] }],
    readChatThread: async () => thread,
    readMarkdownFile: async (path) => ({ path, markdown: "", mtimeMs: 0 }),
    sendChatMessage: async (_id, _text, onDelta) => {
      emit = onDelta;
      return new Promise<ChatMessage>((resolve) => { finish = resolve; });
    },
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: thread.title }));
  await screen.findByText("Recorded decisions");
  fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: "Continue" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  readMarkdown.mockClear();
  emit("New reply");
  await screen.findByText("New reply");
  expect(readMarkdown).not.toHaveBeenCalled();
  thread.messages = [...thread.messages, reply];
  finish(reply);
  await screen.findByText(reply.markdown);
});

it("keeps the saved message and answers again after a failed reply", async () => {
  let attempts = 0;
  const messages: ChatMessage[] = [];
  const data = fixtureData({
    listChatThreads: async () => [],
    createChatThread: async () => ({ id: "failed-thread", title: "", createdAt: "2026-11-30T09:00:00Z", updatedAt: "2026-11-30T09:00:00Z", messages: [] }),
    // The backend saves the user message before asking the model, so even a
    // failed reply leaves the turn in the store.
    sendChatMessage: async (_threadId, text, _onDelta, _selection, _onActivity, _onDispatched, messageId) => {
      attempts += 1;
      messages.push({ id: messageId ?? `u${attempts}`, role: "user", markdown: text, createdAt: "2026-11-30T09:00:00Z" });
      if (attempts === 1) throw { kind: "unavailable" };
      const reply = { id: `a${attempts}`, role: "assistant" as const, markdown: "이번에는 됐어요", createdAt: "2026-11-30T09:01:00Z" };
      messages.push(reply);
      return reply;
    },
    readChatThread: async (threadId) => ({ id: threadId, title: "안녕", createdAt: "2026-11-30T09:00:00Z", updatedAt: "2026-11-30T09:00:00Z", messages: [...messages] }),
  });
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  const editor = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  fireEvent.input(editor, { target: { value: "안녕" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  expect((await screen.findByRole("alert")).textContent).toBe(labels.chatSendError);
  // The saved user turn still renders without a phantom reply bubble.
  expect(screen.getByText("안녕")).toBeTruthy();
  expect(screen.queryByText(labels.chatThinking)).toBeNull();
  // The composer stays open and sending again answers the saved conversation.
  const next = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  expect(next.disabled).toBe(false);
  fireEvent.input(next, { target: { value: "다시 시도" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  expect(await screen.findByText("이번에는 됐어요")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(attempts).toBe(2);
});

it("searches actual history and returns from a thread to the welcome view", async () => {
  render(<LanguageProvider><Chat data={fixtureData({ listChatThreads: async () => threads })} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Project notes" }));
  expect(within(await screen.findByRole("article")).getByText("Recorded decisions")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.searchChats }));
  fireEvent.change(screen.getByRole("searchbox", { name: labels.searchChatsPlaceholder }), { target: { value: "weekend" } });
  expect(screen.queryByRole("button", { name: "Project notes" })).toBeNull();
  expect(screen.getByRole("button", { name: "Weekend plan" })).toBeTruthy();
  fireEvent.click(within(screen.getByRole("region", { name: labels.recentChats })).getByRole("button", { name: labels.newChat }));
  expect(screen.queryByRole("article")).toBeNull();
  expect(await screen.findByRole("button", { name: "Project notes" })).toBeTruthy();
});

it("shows the welcome instead of a blank transcript for an empty saved conversation", async () => {
  render(<LanguageProvider><Chat data={fixtureData({ listChatThreads: async () => threads })} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Weekend plan" }));
  // The previous conversation stays painted while the empty one loads; the
  // welcome replaces it as soon as the (empty) transcript resolves.
  expect(await screen.findByRole("button", { name: labels.characterEditorOpen })).toBeTruthy();
  expect(screen.queryByRole("article")).toBeNull();
});
