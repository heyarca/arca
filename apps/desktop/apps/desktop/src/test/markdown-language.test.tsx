import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { MarkdownContent } from "../components/MarkdownContent";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";

const data = fixtureData();
const codeSample = "\n\n```text\nsample\n```";

it("marks Korean content as Korean in an English interface", () => {
  localStorage.setItem("appLanguage", "en");
  const { container } = render(<LanguageProvider>
    <MarkdownContent source={`회의록입니다.${codeSample}`} variant="chat" data={data} />
  </LanguageProvider>);
  expect(document.documentElement.lang).toBe("en");
  expect(container.querySelector("[data-markdown-root]")?.getAttribute("lang")).toBe("ko");
  expect(screen.getByRole("button", { name: catalogs.en.copyCode })).toBeTruthy();
});

it("does not inherit Korean wrapping in a Korean interface when the text has no Hangul", () => {
  localStorage.setItem("appLanguage", "ko");
  const { container } = render(<LanguageProvider>
    <MarkdownContent source={`Read the [notes](https://fixture.invalid/회의록).${codeSample}`} variant="chat" data={data} />
  </LanguageProvider>);
  expect(document.documentElement.lang).toBe("ko");
  expect(container.querySelector("[data-markdown-root]")?.getAttribute("lang")).toBe("");
  expect(screen.getByRole("button", { name: catalogs.ko.copyCode })).toBeTruthy();
});

it("preserves known content language even when the text quotes Hangul", () => {
  const { container } = render(<MarkdownContent source="The original label says 회의록." contentLanguage="en-US" variant="wiki" data={data} />);
  expect(container.querySelector("[data-markdown-root]")?.getAttribute("lang")).toBe("en-US");
});
