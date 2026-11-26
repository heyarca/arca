import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../App";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

it("opens a fixture chat thread without exposing send or interpreting raw HTML", async () => {
  const title = "Synthetic design review";
  const body = "<script>Example markup</script>";
  render(<App data={fixtureData({ listChatThreads: async () => [{
    id: "fixture-chat", title,
    messages: [{ id: "fixture-message", role: "assistant", markdown: body, createdAt: "2026-11-26T13:08:00Z" }],
  }] })} />);
  fireEvent.click(await screen.findByRole("button", { name: title }));
  const thread = screen.getByRole("article");
  expect(within(thread).getByText(body)).toBeTruthy();
  expect(thread.querySelector("script")).toBeNull();
  expect(within(thread).queryByRole("button", { name: catalogs.en.send })).toBeNull();
});
