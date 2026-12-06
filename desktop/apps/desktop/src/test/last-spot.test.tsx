import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../App";
import type { ChatThread } from "../data/contract";
import { fixtureData } from "./fixtures";

const at = "2026-12-04T09:00:00Z";
const thread = (id: string, title: string): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }] }) as ChatThread;
const threads = [thread("main", "Main chat"), thread("w", "Weekend plan")];
const renderApp = () => render(<App data={fixtureData({ listChatThreads: async () => threads })} />);

it("first launch opens the main chat", async () => {
  localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: "main" }));
  renderApp();
  expect(await screen.findByText("Body of Main chat")).toBeTruthy();
});

it("a later launch reopens the chat the person left", async () => {
  localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: "main" }));
  localStorage.setItem("arca:lastSpot", JSON.stringify({ place: "chat", thread: "w" }));
  renderApp();
  expect(await screen.findByText("Body of Weekend plan")).toBeTruthy();
  expect(screen.queryByText("Body of Main chat")).toBeNull();
});

it("a thread that is gone falls back to the main chat", async () => {
  localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: "main" }));
  localStorage.setItem("arca:lastSpot", JSON.stringify({ place: "chat", thread: "deleted" }));
  renderApp();
  expect(await screen.findByText("Body of Main chat")).toBeTruthy();
});
