import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { MeetingSummary, summaryLines } from "../components/MeetingSummary";
import { modelDisplay } from "../data/worldAgents";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";

const labels = catalogs.en;
const data = { copyMarkdownCode: async () => {}, openMarkdownLink: async () => {} };

it("names a Claude model the way a person says it and leaves unknown models alone", () => {
  expect(modelDisplay("claudeAgent", "claude-opus-5-5")).toBe("Claude Opus 5.5");
  expect(modelDisplay("codex", "openai-sub/gpt-6.2-sol")).toBe("GPT-6.2 Sol");
  expect(modelDisplay("mystery", "my-model-v1")).toBe("my-model-v1");
});

it("reads bullets as lines and old prose as sentences", () => {
  expect(summaryLines("- One\n- Two")).toEqual({ lines: ["One", "Two"], bulleted: true });
  expect(summaryLines("First. Second! Third?")).toEqual({ lines: ["First.", "Second!", "Third?"], bulleted: false });
});

it("shows five bullets and the full text only after Show more", () => {
  const text = Array.from({ length: 7 }, (_, i) => `- Point ${i + 1}`).join("\n");
  render(<LanguageProvider><MeetingSummary data={data} text={text} /></LanguageProvider>);
  expect(screen.getAllByRole("listitem")).toHaveLength(5);
  expect(screen.queryByText("Point 6")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: labels.memoryShowMore }));
  expect(screen.getByText("Point 7")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: labels.workShowLess }));
  expect(screen.queryByText("Point 7")).toBeNull();
});

it("has no Show more when the summary is already short", () => {
  render(<LanguageProvider><MeetingSummary data={data} text={"- Only\n- Two"} /></LanguageProvider>);
  expect(screen.queryByRole("button", { name: labels.memoryShowMore })).toBeNull();
});

it("renders bold and links inside a short summary instead of showing the Markdown marks", () => {
  render(<LanguageProvider><MeetingSummary data={data} text={"- **Ready** for [review](https://example.com/)\n- Second"} /></LanguageProvider>);
  expect(screen.getByRole("link", { name: "review" })).toBeTruthy();
  expect(screen.getByText("Ready").closest("strong")).not.toBeNull();
  expect(screen.queryByText(/\*\*|\]\(/)).toBeNull();
});
