import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../App";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

it("opens a fixture chat thread, renders it safely, and offers send", async () => {
  const title = "Synthetic design review";
  const body = "<script>Example markup</script>";
  const threadFixture = {
    id: "fixture-chat", title, createdAt: "2026-11-26T13:08:00Z", updatedAt: "2026-11-26T13:08:00Z",
    messages: [{ id: "fixture-message", role: "assistant" as const, markdown: body, createdAt: "2026-11-26T13:08:00Z" }],
  };
  render(<App data={fixtureData({
    listChatThreads: async () => [threadFixture],
    readChatThread: async () => threadFixture,
  })} />);
  fireEvent.click(await screen.findByRole("button", { name: title }));
  const thread = await screen.findByRole("article");
  expect(within(thread).getByText(body)).toBeTruthy();
  expect(thread.querySelector("script")).toBeNull();
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: catalogs.en.talkToArca });
  expect(editor.disabled).toBe(false);
  expect(screen.getByRole("button", { name: catalogs.en.send })).toBeTruthy();
});
