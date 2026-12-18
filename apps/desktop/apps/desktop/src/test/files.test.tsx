import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import { readFileSync } from "node:fs";
import { FileBrowser } from "../components/FileBrowser";
import { FilePanel, parseDelimited, splitLine } from "../components/FilePanel";
import type { DesktopData, WorkspaceFile } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";
import { findSelectTrigger, pickOption } from "./select";
import { newChatInProject } from "./sidebar";

const labels = catalogs.en;
const text = (path: string, body: string): WorkspaceFile => ({ path: "/w/" + path, relativePath: path, kind: "text", text: body, truncated: false, size: body.length, mtimeMs: 1 });

it("shows code with line numbers and colors, jumps to a line and opens it in the chosen editor at that line", async () => {
  const openFileInEditor = vi.fn(async () => {});
  const data = fixtureData({
    readWorkspaceFile: async (path) => text(path, "const a = 1;\nconst b = 2;\nconst c = 3;\n"),
    listEditors: async () => ["cursor", "vscode", "file-manager"], openFileInEditor,
  });
  const { container } = render(<FilePanel data={data} path="src/a.ts#L2" threadId="t" onClose={() => {}} onOpenFile={() => {}} />);
  expect(await screen.findByText("3")).toBeTruthy();
  expect(container.querySelector(".file-code")).not.toBeNull();
  const fileStyles = readFileSync("src/styles/markdown-panel.css", "utf8");
  expect(fileStyles.match(/\.file-code\s*\{([^}]+)\}/)?.[1]).toMatch(/font:\s*var\(--code-size\)\/1\.65\s+var\(--mono\)/);
  expect(container.querySelector('[data-line="2"]')?.getAttribute("aria-current")).toBe("true");
  await waitFor(() => expect(container.querySelector(".hljs-keyword")?.textContent).toBe("const"));
  await findSelectTrigger(labels.fileEditor);
  pickOption(labels.fileEditor, "VS Code");
  fireEvent.click(screen.getByRole("button", { name: labels.fileOpenIn.replace("{editor}", "VS Code") }));
  expect(openFileInEditor).toHaveBeenCalledWith("/w/src/a.ts", "t", { editor: "vscode", line: 2 });
});

it("reads CSV as a table, hands Markdown to the document view and offers another app for binaries", async () => {
  const data = fixtureData({ readWorkspaceFile: async (path) => path.endsWith(".bin")
    ? { ...text(path, ""), kind: "binary", text: undefined } : text(path, 'name,note\nAda,"likes, commas"\n'),
    readMarkdownFile: async (path) => ({ path, markdown: "# Title", mtimeMs: 1 }), listEditors: async () => ["file-manager"] });
  const { unmount } = render(<FilePanel data={data} path="people.csv" threadId="t" onClose={() => {}} onOpenFile={() => {}} />);
  expect(await screen.findByRole("columnheader", { name: "note" })).toBeTruthy();
  expect(screen.getByRole("cell", { name: "likes, commas" })).toBeTruthy();
  unmount();
  const md = render(<FilePanel data={data} path="README.md" threadId="t" onClose={() => {}} onOpenFile={() => {}} />);
  expect(await screen.findByRole("heading", { name: "Title" })).toBeTruthy();
  md.unmount();
  render(<FilePanel data={data} path="x.bin" threadId="t" onClose={() => {}} onOpenFile={() => {}} />);
  expect(await screen.findByText(labels.fileBinary)).toBeTruthy();
  expect(screen.getAllByRole("button", { name: labels.fileOpenIn.replace("{editor}", labels.fileDefaultApp) }).length).toBeGreaterThan(0);
  expect(parseDelimited('a\t"b\nc"\n', "\t")).toEqual([["a", "b\nc"]]);
  expect(splitLine("a.ts#L9")).toEqual({ path: "a.ts", line: 9 });
});

it("browses folders lazily, finds files by name and opens content matches at their line", async () => {
  const listFiles = vi.fn(async (_scope: string, dir: string) => ({ truncated: false, entries: dir === ""
    ? [{ path: "z.md", kind: "file" as const }, { path: "src", kind: "directory" as const }]
    : [{ path: "src/app.ts", kind: "file" as const }] }));
  const opened: string[] = [];
  let mode: "tree" | "find" | "grep" = "tree";
  const data = fixtureData({ listFiles,
    findFiles: async () => ({ truncated: false, entries: [{ path: "src/app.ts", kind: "file" }] }),
    searchFileContents: vi.fn(async () => ({ truncated: false, matches: [{ path: "src/app.ts", lineNumber: 7, lineContent: "let total = 0;", matchRanges: [{ start: 4, end: 9 }] }] })) });
  const view = () => <FileBrowser data={data} scope="project:p" mode={mode} onMode={(m) => { mode = m; rerender(view()); }} onOpen={(p) => opened.push(p)} onClose={() => {}} />;
  const { rerender } = render(view());
  const tree = await screen.findByRole("tree", { name: labels.fileBrowser });
  expect(within(tree).getAllByRole("button").map(b => b.textContent)).toEqual(["src", "z.md"]);
  fireEvent.click(within(tree).getByRole("button", { name: "src" }));
  fireEvent.click(await screen.findByRole("button", { name: "app.ts" }));
  expect(listFiles).toHaveBeenLastCalledWith("project:p", "src");
  expect(opened).toEqual(["src/app.ts"]);
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "app" } });
  fireEvent.click(await screen.findByRole("button", { name: /app\.ts/ }));
  expect(opened.at(-1)).toBe("src/app.ts");
  fireEvent.click(screen.getByRole("radio", { name: labels.fileContents }));
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "total" } });
  fireEvent.click(screen.getByRole("button", { name: labels.fileRegex }));
  await waitFor(() => expect(data.searchFileContents).toHaveBeenLastCalledWith("project:p", { query: "total", caseSensitive: false, wholeWord: false, regex: true }));
  const hit = await screen.findByText("total");
  expect(hit.tagName).toBe("MARK");
  fireEvent.click(hit.closest("button")!);
  expect(opened.at(-1)).toBe("src/app.ts#L7");
});

it("opens Go to file with ⌘P in a project chat", async () => {
  const data: DesktopData = fixtureData({
    listProjects: async () => [{ id: "a", title: "Alpha", workspaceRoot: "/repos/Alpha" }],
    listFiles: async () => ({ entries: [], truncated: false }), findFiles: async () => ({ entries: [], truncated: false }),
  });
  render(<App data={data} />);
  await newChatInProject("Alpha");
  fireEvent.keyDown(window, { key: "p", metaKey: true });
  const panel = await screen.findByRole("complementary", { name: labels.fileBrowser });
  expect(within(panel).getByRole("searchbox", { name: labels.fileFindPlaceholder })).toBe(document.activeElement);
});
