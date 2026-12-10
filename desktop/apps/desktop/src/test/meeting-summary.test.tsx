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
  expect(summaryLines("- One\n- Two")).toEqual({ lines: ["One", "Two"], bulleted: true, rows: ["- One", "- Two"] });
  expect(summaryLines("First. Second! Third?")).toEqual({ lines: ["First.", "Second!", "Third?"], bulleted: false, rows: [] });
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

it("keeps a short summary's headings and lists as they are instead of flattening them into one line", () => {
  const text = "## Decisions\n- Ship Friday\n- Hold pricing\n\n## Next\nSend the deck.";
  const { container } = render(<LanguageProvider><MeetingSummary data={data} text={text} /></LanguageProvider>);
  expect(screen.getAllByRole("heading").map((h) => h.textContent)).toEqual(["Decisions", "Next"]);
  expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Ship Friday", "Hold pricing"]);
  expect(screen.getByText("Send the deck.")).toBeTruthy();
  expect(container.textContent).not.toMatch(/##/);
  expect(screen.queryByRole("button", { name: labels.memoryShowMore })).toBeNull();
});

it("keeps nested bullets and mixed text-and-list summaries whole", () => {
  const nested = render(<LanguageProvider><MeetingSummary data={data} text={"- Plan\n  - Draft\n  - Review\n- Ship"} /></LanguageProvider>);
  expect(nested.container.querySelectorAll("ul ul li")).toHaveLength(2);
  nested.unmount();
  render(<LanguageProvider><MeetingSummary data={data} text={"We agreed on three things:\n- One\n- Two"} /></LanguageProvider>);
  expect(screen.getByText(/We agreed on three things/)).toBeTruthy();
  expect(screen.getAllByRole("listitem")).toHaveLength(2);
});

it("cuts a long structured summary by height and offers Show more", () => {
  const scroll = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollHeight");
  Object.defineProperty(HTMLElement.prototype, "scrollHeight", { configurable: true, get: () => 900 });
  try {
    render(<LanguageProvider><MeetingSummary data={data} text={"# Long\n- a\n- b"} /></LanguageProvider>);
    fireEvent.click(screen.getByRole("button", { name: labels.memoryShowMore }));
    expect(screen.getByRole("button", { name: labels.workShowLess })).toBeTruthy();
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
  } finally {
    if (scroll) Object.defineProperty(HTMLElement.prototype, "scrollHeight", scroll); else delete (HTMLElement.prototype as { scrollHeight?: number }).scrollHeight;
  }
});

it("keeps a numbered summary an ordered list, in the short view and after Show more", () => {
  const text = Array.from({ length: 7 }, (_, i) => `${i + 1}. Step ${i + 1}`).join("\n");
  const { container } = render(<LanguageProvider><MeetingSummary data={data} text={text} /></LanguageProvider>);
  expect(container.querySelector("ol")).toBeTruthy();
  expect(container.querySelector("ul")).toBeNull();
  expect(screen.getAllByRole("listitem")).toHaveLength(5);
  fireEvent.click(screen.getByRole("button", { name: labels.memoryShowMore }));
  expect(container.querySelector("ol")).toBeTruthy();
  expect(container.querySelector("ul")).toBeNull();
});
