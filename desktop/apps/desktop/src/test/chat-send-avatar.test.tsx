import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Chat } from "../screens/Chat";
import { AppearanceProvider } from "../design/appearance";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";
import type { ChatActivity, ChatMessage, ChatThread, DesktopData } from "../data/contract";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";
function thread(messages: ChatMessage[] = [{ id: "prior", role: "assistant", markdown: "Ready", createdAt: at }]): ChatThread {
  return { id: "thread", title: "Synthetic", createdAt: at, updatedAt: at, messages: [...messages] };
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(next => { resolve = next; });
  return { promise, resolve };
}
function renderChat(data: DesktopData) {
  return render(<LanguageProvider><AppearanceProvider><Chat data={data} /></AppearanceProvider></LanguageProvider>);
}
function editor() { return screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca }); }

it("clears the accepted message while its user bubble and Working row are visible, before the model replies", async () => {
  const reply = deferred<ChatMessage>();
  const messages: ChatMessage[] = [{ id: "prior", role: "assistant", markdown: "Ready", createdAt: at }];
  const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async (_id, text, _delta, _selection, _activity, accepted, messageId) => {
    messages.push({ id: messageId!, role: "user", markdown: text, createdAt: at });
    accepted?.();
    return reply.promise;
  });
  renderChat(fixtureData({ listChatThreads: async () => [thread(messages)], readChatThread: async () => thread(messages), sendChatMessage }));
  fireEvent.click(await screen.findByRole("button", { name: "Synthetic" }));
  await screen.findByRole("article");
  fireEvent.input(editor(), { target: { value: "who are you" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  expect(await within(screen.getByRole("article")).findByText("who are you")).toBeTruthy();
  expect(await screen.findByText(labels.chatWorking)).toBeTruthy();
  await waitFor(() => expect(editor().value).toBe(""));
  expect(sendChatMessage).toHaveBeenCalledTimes(1);
  reply.resolve({ id: "reply", role: "assistant", markdown: "Synthetic reply", createdAt: at });
});

it("clears a stored message when work begins even if the dispatch callback is delayed", async () => {
  const reply = deferred<ChatMessage>();
  const messages: ChatMessage[] = [{ id: "prior", role: "assistant", markdown: "Ready", createdAt: at }];
  let activity!: (row: ChatActivity) => void;
  const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async (_id, text, _delta, _selection, onActivity, _accepted, messageId) => {
    messages.push({ id: messageId!, role: "user", markdown: text, createdAt: at });
    activity = onActivity!;
    return reply.promise;
  });
  renderChat(fixtureData({ listChatThreads: async () => [thread(messages)], readChatThread: async () => thread(messages), sendChatMessage }));
  fireEvent.click(await screen.findByRole("button", { name: "Synthetic" }));
  await screen.findByRole("article");
  fireEvent.input(editor(), { target: { value: "who are you" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  expect(await within(screen.getByRole("article")).findByText("who are you")).toBeTruthy();
  activity({ id: "working", type: "command_execution" });
  await waitFor(() => expect(editor().value).toBe(""));
  expect(screen.getByText(labels.chatWorking)).toBeTruthy();
  reply.resolve({ id: "reply", role: "assistant", markdown: "Done", createdAt: at });
});

it("retains a rejected draft and does not erase text changed while acceptance is pending", async () => {
  const ack = deferred<void>();
  let attempts = 0;
  const messages: ChatMessage[] = [{ id: "prior", role: "assistant", markdown: "Ready", createdAt: at }];
  const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async (_id, text, _delta, _selection, _activity, accepted, messageId) => {
    attempts++;
    if (attempts === 1) throw new Error("not accepted");
    await ack.promise;
    messages.push({ id: messageId!, role: "user", markdown: text, createdAt: at });
    accepted?.();
    const result: ChatMessage = { id: "reply", role: "assistant", markdown: "Done", createdAt: at };
    messages.push(result);
    return result;
  });
  renderChat(fixtureData({ listChatThreads: async () => [thread(messages)], readChatThread: async () => thread(messages), sendChatMessage,
    sendFollowUp: async () => {} }));
  fireEvent.click(await screen.findByRole("button", { name: "Synthetic" }));
  await screen.findByRole("article");
  fireEvent.input(editor(), { target: { value: "try once" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  await screen.findByRole("alert");
  expect(editor().value).toBe("try once");
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  fireEvent.input(editor(), { target: { value: "next thought" } });
  ack.resolve();
  await screen.findByText("Done");
  expect(editor().value).toBe("next thought");
  expect(sendChatMessage).toHaveBeenCalledTimes(2);
});

it("uses the persisted character color for Working and updates on a live color change, independent of chat color", async () => {
  localStorage.setItem("arcaCharacterColor", "cream");
  localStorage.setItem("arcaChatColor", "blue");
  const current = thread([{ id: "user", role: "user", markdown: "who are you", createdAt: at }]);
  current.status = "running";
  const view = renderChat(fixtureData({ listChatThreads: async () => [current], readChatThread: async () => current }));
  fireEvent.click(await screen.findByRole("button", { name: "Synthetic" }));
  const working = (await screen.findByText(labels.chatWorking)).closest(".working-row")!;
  const workingCharacter = () => working.querySelector<HTMLElement>(".typing-eyes .arca-pet");
  expect(workingCharacter()?.dataset.character).toBe("cream");
  expect(workingCharacter()?.querySelectorAll(".arca-pet-art > img")).toHaveLength(1);
  expect(workingCharacter()?.querySelector<HTMLImageElement>(".arca-pet-art > img")?.style.filter).toContain("url(#arca-tint-");
  const creamTable = workingCharacter()?.querySelector("feFuncR")?.getAttribute("tableValues");
  fireEvent.click(screen.getByRole("button", { name: labels.characterEditorOpen }));
  fireEvent.click(within(screen.getByRole("radiogroup", { name: labels.characterColor })).getByRole("radio", { name: "Sky" }));
  expect(workingCharacter()?.dataset.character).toBe("sky");
  expect(workingCharacter()?.querySelector("feFuncR")?.getAttribute("tableValues")).not.toBe(creamTable);
  expect(document.documentElement.dataset.chatColor).toBe("blue");
  view.unmount();
  localStorage.removeItem("arcaCharacterColor");
  localStorage.removeItem("arcaChatColor");
});
