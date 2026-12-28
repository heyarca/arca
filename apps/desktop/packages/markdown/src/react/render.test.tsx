// @vitest-environment jsdom
import { cleanup, fireEvent, render as mount, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { projectVariant, validateMarkdownLink } from "../core/index.js";
import type { BlockNode, InlineNode } from "../core/index.js";
import { render } from "./index.js";
import { fixture, labels } from "./test-fixtures.js";

vi.mock("../core/index.js", { spy: true });

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function mockFullVariants() {
  vi.mocked(projectVariant).mockImplementation((doc, variant) => {
    if (variant === "compact") throw new Error("Set a compact projection explicitly in the test.");
    return { kind: variant, blocks: doc.blocks, showCodeHeader: variant === "chat" };
  });
}

const docsUrl = "https://example.invalid/notes";

function linkNode(f: ReturnType<typeof fixture>, url = docsUrl): InlineNode {
  return { ...f.source(), kind: "link", target: { kind: "external", url }, children: [f.inline("Notes")] };
}

describe("Markdown variants", () => {
  it("renders semantic blocks and copies only the payload in Chat", async () => {
    mockFullVariants();
    const f = fixture();
    const payload = "  first()\nsecond()  ";
    const code: BlockNode = { ...f.source(), kind: "code", info: "typescript", run: f.run(payload), copyText: payload };
    const heading: BlockNode = { ...f.source(), kind: "heading", level: 2, legacy: false, children: [f.inline("Section")] };
    const prose = f.paragraph(
      f.inline("한글"), f.inline("\n", "break"),
      { ...f.source(), kind: "strong", children: [f.inline("bold")] },
      { ...f.source(), kind: "emphasis", children: [f.inline("italic")] },
      { ...f.source(), kind: "strike", children: [f.inline("strike")] },
      f.inline("inline", "inlineCode"), f.inline("$x_1$", "math"),
    );
    const quote: BlockNode = { ...f.source(), kind: "quote", blocks: [f.paragraph(f.inline("Quote"))] };
    const divider = { ...f.source(), kind: "thematicBreak" } as const;
    const onCopyCode = vi.fn();
    const { container } = mount(render(f.document(heading, prose, quote, divider, code), "chat", {
      labels, lang: "ko", onCopyCode,
    }));

    expect(screen.getByRole("heading", { name: "Section", level: 2 })).toBeTruthy();
    expect(screen.getByRole("separator")).toBeTruthy();
    expect(container.querySelector("blockquote")?.textContent).toBe("Quote");
    expect(container.querySelector("p")?.textContent).toBe("한글\nbolditalicstrikeinline$x_1$");
    expect(container.querySelector("strong")?.textContent).toBe("bold");
    expect(container.querySelector("em")?.textContent).toBe("italic");
    expect(container.querySelector("del")?.textContent).toBe("strike");
    expect(container.querySelector("p code")?.textContent).toBe("inline");
    expect(container.firstElementChild?.getAttribute("lang")).toBe("ko");
    expect(screen.getByText("typescript")).toBeTruthy();
    expect(container.querySelector("pre code")?.textContent).toBe(payload);
    expect(onCopyCode).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: labels.copy }));
    expect(onCopyCode).toHaveBeenCalledExactlyOnceWith(payload);
  });

  it("omits the language header and control in Paper but keeps the code selectable", () => {
    mockFullVariants();
    const f = fixture();
    const code: BlockNode = { ...f.source(), kind: "code", info: "text", run: f.run("example"), copyText: "example" };
    const onCopyCode = vi.fn();
    const { container } = mount(render(f.document(code), "wiki", { labels, onCopyCode }));
    expect(container.querySelector("pre code [data-markdown-run]")?.textContent).toBe("example");
    expect(screen.queryByText("text")).toBeNull();
    expect(screen.queryByRole("button")).toBeNull();
    expect(onCopyCode).not.toHaveBeenCalled();
  });

  it("uses the core compact projection as a non-interactive preview", () => {
    const f = fixture();
    const doc = f.document(f.paragraph(linkNode(f)));
    vi.mocked(projectVariant).mockReturnValue({ kind: "compact", text: "Notes Example" });
    const onOpenLink = vi.fn();
    mount(render(doc, "compact", { labels, onOpenLink }));
    expect(screen.getByText("Notes Example").childElementCount).toBe(0);
    expect(projectVariant).toHaveBeenCalledWith(doc, "compact");
    expect(screen.queryByRole("link")).toBeNull();
    expect(onOpenLink).not.toHaveBeenCalled();
  });
});

describe("Markdown trust boundary", () => {
  it("intercepts click paths and activates only unmodified primary click or Enter", async () => {
    mockFullVariants();
    vi.mocked(validateMarkdownLink).mockReturnValue({ kind: "external", url: docsUrl });
    const f = fixture();
    const onOpenLink = vi.fn();
    const outerClick = vi.fn();
    const outerKeyDown = vi.fn();
    mount(<div onClick={outerClick} onKeyDown={outerKeyDown}>
      {render(f.document(f.paragraph(linkNode(f))), "chat", { labels, onOpenLink })}
    </div>);
    const link = screen.getByRole("link", { name: "Notes" });
    expect(link.tabIndex).toBe(0);
    expect(link.closest("a[href], [target]")).toBeNull();
    expect(fireEvent(link, new MouseEvent("auxclick", { button: 1, bubbles: true, cancelable: true }))).toBe(false);
    expect(fireEvent.click(link, { button: 1 })).toBe(false);
    expect(fireEvent.contextMenu(link)).toBe(false);
    for (const key of ["metaKey", "ctrlKey", "shiftKey", "altKey"]) {
      expect(fireEvent.click(link, { [key]: true })).toBe(false);
      expect(fireEvent.keyDown(link, { key: "Enter", [key]: true })).toBe(false);
    }
    expect(fireEvent.keyDown(link, { key: "Enter", repeat: true })).toBe(false);
    expect(onOpenLink).not.toHaveBeenCalled();
    const selection = document.getSelection()!;
    selection.selectAllChildren(link);
    expect(fireEvent.click(link, { button: 0 })).toBe(false);
    expect(onOpenLink).not.toHaveBeenCalled();
    selection.removeAllRanges();
    expect(fireEvent.click(link, { button: 0 })).toBe(false);
    expect(onOpenLink).toHaveBeenCalledExactlyOnceWith(docsUrl, "external");
    onOpenLink.mockClear();
    link.focus();
    await userEvent.keyboard("{Enter}");
    expect(onOpenLink).toHaveBeenCalledExactlyOnceWith(docsUrl, "external");
    expect(outerClick).not.toHaveBeenCalled();
    expect(outerKeyDown).not.toHaveBeenCalled();
  });

  it("renders raw HTML literally, images as alt text, and unsafe link labels without actions", () => {
    mockFullVariants();
    vi.mocked(validateMarkdownLink).mockReturnValue({ kind: "rejected" });
    const f = fixture();
    const html = '<img src="https://example.invalid/image.png" onerror="alert(1)">';
    const forged = "javascript:alert(1)";
    const onOpenLink = vi.fn();
    const rejected: InlineNode = { ...f.source(), kind: "link", target: { kind: "rejected" }, children: [f.inline("Blocked")] };
    const literal: BlockNode = { ...f.source(), kind: "literal", run: f.run("<!-- hidden? -->") };
    const { container } = mount(render(f.document(f.paragraph(
      f.inline(html, "html"), f.inline("An image", "imageAlt"), linkNode(f, forged), rejected,
    ), literal), "chat", { labels, onOpenLink }));
    expect(container.querySelector("img, a, [href], [src], [onerror]")).toBeNull();
    expect(screen.getByText(html)).toBeTruthy();
    expect(screen.getByText("<!-- hidden? -->")).toBeTruthy();
    expect(screen.getByText("An image")).toBeTruthy();
    expect(screen.getByText("Blocked")).toBeTruthy();
    expect(screen.queryByRole("link")).toBeNull();
    expect(validateMarkdownLink).toHaveBeenCalledExactlyOnceWith(forged);
    fireEvent.click(screen.getByText("Notes"));
    expect(onOpenLink).not.toHaveBeenCalled();
  });
});

describe("Markdown tables and task lists", () => {
  it("keeps table cells in reading order with column headers and a keyboard overflow region", () => {
    mockFullVariants();
    const f = fixture();
    const cell = (text: string) => ({ ...f.source(), children: [f.inline(text)] });
    const table: BlockNode = {
      ...f.source(), kind: "table", align: ["left", "right"], header: [cell("Name"), cell("Value")],
      rows: [[cell("First"), cell("One")], [cell("Second")]],
    };
    vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(280);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(130);
    mount(render(f.document(table), "chat", { labels }));
    const region = screen.getByRole("region", { name: labels.table });
    const tableElement = within(region).getByRole("table");
    expect(region.tabIndex).toBe(0);
    expect(within(tableElement).getAllByRole("columnheader").map((header) => header.textContent)).toEqual(["Name", "Value"]);
    expect(within(tableElement).getAllByRole("columnheader").every((header) => header.getAttribute("scope") === "col")).toBe(true);
    expect(within(tableElement).getAllByRole("cell").map((body) => body.textContent)).toEqual(["First", "One", "Second", ""]);
  });

  it("does not add a tab stop when a table fits", () => {
    mockFullVariants();
    const f = fixture();
    const table: BlockNode = {
      ...f.source(), kind: "table", align: [null], header: [{ ...f.source(), children: [f.inline("Column")] }], rows: [],
    };
    mount(render(f.document(table), "chat", { labels }));
    expect(screen.getByRole("table").parentElement?.hasAttribute("tabindex")).toBe(false);
  });

  it("retains ordered starts, presents read-only checkboxes, and renders the core's capped list tail", async () => {
    mockFullVariants();
    const f = fixture();
    const nested = (level: number): BlockNode => level > 6
      ? { ...f.source(), kind: "literal", run: f.run("- Keep this literal") }
      : {
        ...f.source(), kind: "list", ordered: level === 1, start: level === 1 ? 4 : null,
        items: [{ ...f.source(), checked: level === 1 ? true : level === 2 ? false : null,
          blocks: [f.paragraph(f.inline("Task text")), nested(level + 1)] }],
      };
    mount(render(f.document(nested(1)), "chat", { labels }));
    const lists = screen.getAllByRole("list");
    expect(lists).toHaveLength(6);
    expect(lists[0]?.tagName).toBe("OL");
    expect(lists[0]?.getAttribute("start")).toBe("4");
    expect(lists[1]?.tagName).toBe("UL");
    expect(screen.getByText("- Keep this literal")).toBeTruthy();
    const checked = screen.getByRole<HTMLInputElement>("checkbox", { name: labels.checkedTask, checked: true });
    const unchecked = screen.getByRole<HTMLInputElement>("checkbox", { name: labels.uncheckedTask, checked: false });
    expect(checked.disabled && unchecked.disabled).toBe(true);
    await userEvent.click(checked);
    await userEvent.click(unchecked);
    expect(checked.checked).toBe(true);
    expect(unchecked.checked).toBe(false);
  });
});

describe("host hooks for the Markdown file viewer", () => {
  const labels = { copy: "Copy", table: "Table", code: "Code", checkedTask: "Done", uncheckedTask: "Open" };
  it("keeps chat output unchanged without hooks and opens files, images and highlighted code with them", async () => {
    const { parse } = await import("../core/index.js");
    const { render: draw } = await import("./render.js");
    const { render: mount, screen, fireEvent, cleanup } = await import("@testing-library/react");
    const source = "See [the plan](docs/plan.md) and `notes/todo.md`.\n\n![Diagram](./diagram.png)\n\n```js\nconst a = 1;\n```";
    const doc = parse(source, { profile: "arca" });
    const plain = mount(draw(doc, "chat", { labels }));
    expect(plain.container.querySelector("img, [role=link]")).toBeNull();
    cleanup();
    const opened: string[] = [];
    const view = mount(draw(doc, "wiki", { labels, onOpenFile: (path) => opened.push(path),
      resolveImage: (src) => `arca-file://${src}`, highlightCode: (code) => <span data-hl="">{code}</span> }));
    fireEvent.click(screen.getByText("the plan"));
    fireEvent.click(screen.getByText("notes/todo.md"));
    expect(opened).toEqual(["docs/plan.md", "notes/todo.md"]);
    expect(view.container.querySelector("img")?.getAttribute("src")).toBe("arca-file://./diagram.png");
    expect(view.container.querySelector("[data-hl]")?.textContent).toBe("const a = 1;");
  });

  it("opens any file a chat links to by its full path, and in a document only documents", async () => {
    const { parse } = await import("../core/index.js");
    const { render: draw } = await import("./render.js");
    const { render: mount, screen, fireEvent, cleanup } = await import("@testing-library/react");
    const doc = parse("[table](/work/요금제.csv), [line](/src/app.ts:12:4), [spaced](</a b/c.csv>) and [plan](/work/plan.md)", { profile: "arca" });
    const opened: string[] = [];
    const hooks = { labels, onOpenFile: (path: string) => { opened.push(path); } };
    mount(draw(doc, "chat", hooks));
    for (const name of ["table", "line", "spaced", "plan"]) fireEvent.click(screen.getByText(name));
    expect(opened).toEqual(["/work/요금제.csv", "/src/app.ts#L12", "/a b/c.csv", "/work/plan.md"]);
    cleanup();
    mount(draw(doc, "wiki", hooks));
    expect(screen.getAllByRole("link").map((link) => link.textContent)).toEqual(["plan"]);
  });
});
