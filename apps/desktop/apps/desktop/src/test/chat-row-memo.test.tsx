import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { ChatThread } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const renders = new Map<string, number>();
vi.mock("../components/MarkdownContent", async (original) => {
  const real = await original<typeof import("../components/MarkdownContent")>();
  return { ...real, MarkdownContent: (props: Parameters<typeof real.MarkdownContent>[0]) => {
    renders.set(props.source, (renders.get(props.source) ?? 0) + 1);
    return real.MarkdownContent(props);
  } };
});
const { App } = await import("../App");
const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";

it("streaming a reply does not re-render the earlier replies", async () => {
  const thread: ChatThread = { id: "one", title: "First", createdAt: at, updatedAt: at, status: "completed",
    messages: [{ id: "u1", runId: "r1", role: "user", markdown: "hi", createdAt: at }, { id: "m1", runId: "r1", role: "assistant", markdown: "Earlier reply", createdAt: at }] };
  let push: (delta: string) => void = () => {};
  let finish: () => void = () => {};
  const sendChatMessage = vi.fn((_id: string, _text: string, onDelta: (delta: string) => void) => new Promise<never>((resolve) => {
    push = onDelta;
    finish = () => resolve({ id: "x", role: "assistant", markdown: "done", createdAt: at } as never);
  }));
  render(<App data={fixtureData({ listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread), sendChatMessage })} />);
  fireEvent.click(await screen.findByRole("button", { name: "First" }));
  await screen.findByText("Earlier reply");
  fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: "more" } });
  fireEvent.click(screen.getByRole("button", { name: labels.send }));
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 50)); });
  const before = renders.get("Earlier reply") ?? 0;
  for (let i = 0; i < 5; i++) await act(async () => { push(` chunk${i}`); await new Promise((resolve) => setTimeout(resolve, 30)); });
  expect((renders.get("Earlier reply") ?? 0) - before).toBe(0);
  await act(async () => finish());
});
