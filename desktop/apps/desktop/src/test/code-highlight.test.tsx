import { render, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { MarkdownContent } from "../components/MarkdownContent";
import { LanguageProvider } from "../strings/language";

const data = { copyMarkdownCode: async () => {}, openMarkdownLink: async () => {} };

it("colors a fenced code block once the highlighter loads, and leaves unknown languages and plain text alone", async () => {
  const { container, rerender } = render(<LanguageProvider><MarkdownContent variant="chat" data={data} source={"Here:\n\n```ts\nconst n: number = 1;\n```\n\n```mystery\nconst n = 1;\n```"} /></LanguageProvider>);
  await waitFor(() => expect(container.querySelector(".hljs-keyword")?.textContent).toBe("const"));
  const blocks = container.querySelectorAll(".arca-markdown-code code");
  expect(blocks[0]!.textContent).toBe("const n: number = 1;");
  expect(blocks[1]!.querySelector(".hljs")).toBeNull();
  expect(blocks[1]!.textContent).toBe("const n = 1;");
  rerender(<LanguageProvider><MarkdownContent variant="chat" data={data} source="No code here, only `const` inline." /></LanguageProvider>);
  expect(container.querySelector(".hljs")).toBeNull();
});
