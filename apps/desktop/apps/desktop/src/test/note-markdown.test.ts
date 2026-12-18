import { Editor } from "@tiptap/core";
import { afterEach, describe, expect, it } from "vitest";
import { noteExtensions } from "../components/notes/extensions";

let editor: Editor | null = null;
afterEach(() => { editor?.destroy(); editor = null; });

function load(markdown: string) {
  editor = new Editor({ extensions: noteExtensions(""), content: markdown, contentType: "markdown" });
  return editor;
}

const NOTE = `# Pilot kickoff

Agenda for **Monday** with *Hana* and \`code\`. See [the plan](https://example.com/plan).

- one
- two

1. first
2. second

- [ ] call the bank
- [x] book the room

> a quote

> [!TIP]
> Keep it short.

<details open>
<summary>More context</summary>

Hidden body

</details>

| Who | What |
| --- | --- |
| Hana | Estimate |

\`\`\`ts
const x = 1;
\`\`\`

---

Last line`;

describe("note markdown", () => {
  it("reads every block kind and writes the same markdown back", () => {
    const e = load(NOTE);
    const types = new Set<string>();
    e.state.doc.descendants((n) => { types.add(n.type.name); });
    for (const t of ["heading", "bulletList", "orderedList", "taskList", "taskItem", "blockquote", "callout", "details", "detailsSummary", "table", "codeBlock", "horizontalRule"]) {
      expect(types, t).toContain(t);
    }
    const out = e.getMarkdown();
    expect(out).toContain("- [ ] call the bank");
    expect(out).toContain("- [x] book the room");
    expect(out).toContain("> [!TIP]\n> Keep it short.");
    expect(out).toContain("<details open>\n<summary>More context</summary>\n\nHidden body\n\n</details>");
    expect(out).toContain("| Who");
    expect(out).toContain("[the plan](https://example.com/plan)");
    expect(load(out).getMarkdown()).toBe(out);
    if (process.env.SHOW_MD) console.log(out);
  });
});
