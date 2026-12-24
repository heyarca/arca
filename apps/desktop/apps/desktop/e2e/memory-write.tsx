// Visual proof for the Wiki's My notes: the editor with a table, toggle and to-dos, the slash menu,
// the ✦ sort chips, the note chat, and quick capture. Synthetic notes only, in-memory daemon.
// Params: scene=editor|slash|chips|chat|capture|wiki, theme=light|dark, lang=en|ko, withoutNotes.
import { createRoot } from "react-dom/client";
import type { Editor } from "@tiptap/core";
import { LibrarySplit } from "../src/components/LibrarySplit";
import { Library } from "../src/screens/Library";
import { MemoryWiki } from "../src/screens/MemoryWiki";
import type { MemorySegment } from "../src/screens/MemoryWiki";
import { AppearanceProvider } from "../src/design/appearance";
import { LanguageProvider } from "../src/strings/language";
import type { MyNote, MyNoteRow, MyNotesData, NoteSorting } from "../src/data/myNotes";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";
import "../src/styles/swift-library.css";

const params = new URLSearchParams(location.search);
const scene = params.get("scene") ?? "editor";
const ko = params.get("lang") === "ko";
localStorage.setItem("appLanguage", ko ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");
const now = Date.parse("2026-12-04T10:20:00+09:00");

const body = ko ? `# 온실 파일럿 킥오프

**금요일**까지 견적을 정리하고 [@Hana Kim](arca://person/p-hana)에게 공유해요.

- [ ] 견적서 초안 보내기
- [x] 회의실 예약하기
- [ ] 센서 업체 두 곳 비교하기

<details open>
<summary>지난 미팅에서 나온 이야기</summary>

습도 센서는 두 종류를 같이 시험해 보기로 했어요.

</details>

| 항목 | 담당 | 마감 |
| --- | --- | --- |
| 견적 | 나 | 12/5 |
| 센서 | Hana | 12/9 |

> [!TIP]
> 숫자는 다음 주 화요일에 한 번 더 확인해요.` : `# Greenhouse pilot kickoff

Wrap up the estimate by **Friday** and share it with [@Hana Kim](arca://person/p-hana).

- [ ] Send the draft estimate
- [x] Book the meeting room
- [ ] Compare two sensor vendors

<details open>
<summary>What came up last time</summary>

We agreed to trial both humidity sensors side by side.

</details>

| Item | Owner | Due |
| --- | --- | --- |
| Estimate | Me | Dec 5 |
| Sensors | Hana | Dec 9 |

> [!TIP]
> Re-check the numbers next Tuesday.`;

const sorted: NoteSorting = { state: "done", kind: "followup", tags: ko ? ["온실", "견적"] : ["greenhouse", "estimate"],
  people: [{ id: "p-hana", name: "Hana Kim" }], projects: [{ id: "x-pilot", name: ko ? "온실 파일럿" : "Greenhouse pilot" }],
  todos: [{ id: "t1", action: "a" }, { id: "t2", action: "b" }] };
const seed: MyNote[] = [
  { id: "n-pilot", title: ko ? "온실 파일럿 킥오프" : "Greenhouse pilot kickoff", markdown: body, preview: ko ? "금요일까지 견적을 정리하고" : "Wrap up the estimate by Friday",
    createdAt: now - 3_600_000, updatedAt: now - 60_000, sorting: scene === "editor" ? null : sorted },
  { id: "n-todo", title: ko ? "할 일" : "To do", markdown: ko ? "# 할 일\n\n- [ ] 치과 예약 바꾸기" : "# To do\n\n- [ ] Call the dentist to reschedule", preview: ko ? "치과 예약 바꾸기" : "Call the dentist to reschedule",
    createdAt: now - 86_400_000, updatedAt: now - 7_200_000, sorting: { state: "done", kind: "todo", todos: [{ id: "t3", action: "x" }] } },
  { id: "n-trip", title: ko ? "도쿄 출장" : "Tokyo trip", markdown: ko ? "도쿄 출장\n\n- 1월 9일 출국" : "Tokyo trip\n\n- fly in Jan 9", preview: ko ? "1월 9일 출국" : "fly in Jan 9",
    createdAt: now - 2 * 86_400_000, updatedAt: now - 86_400_000, sorting: { state: "done", kind: "reference" } },
  { id: "n-idea", title: ko ? "동네 빵집 마감 알림" : "Bakery closing-time alerts", markdown: ko ? "동네 빵집 마감 알림" : "Bakery closing-time alerts", preview: "",
    createdAt: now - 3 * 86_400_000, updatedAt: now - 2 * 86_400_000, sorting: { state: "done", kind: "idea" } },
];
const notes = new Map(seed.map((n) => [n.id, n]));
const rowOf = (n: MyNote): MyNoteRow => ({ id: n.id, title: n.title, preview: n.preview, createdAt: n.createdAt, updatedAt: n.updatedAt, sorting: n.sorting });
// Quick capture holds its write so the screenshot catches the line mid-flight.
const hold = scene === "capture" ? new Promise<void>(() => {}) : Promise.resolve();
const myNotes: MyNotesData = {
  list: async () => [...notes.values()].sort((a, b) => b.updatedAt - a.updatedAt).map(rowOf),
  search: async () => [],
  read: async (id) => notes.get(id)!,
  save: async (id, markdown) => { await hold; const n = { ...(notes.get(id) ?? seed[0]!), id, markdown, updatedAt: Date.now() }; notes.set(id, n); return rowOf(n); },
  settle: async () => ({ sorting: sorted }),
  remove: async (id) => { notes.delete(id); },
  undoSorting: async () => ({ sorting: { state: "undone" } }),
};
const at = "2026-12-04T01:20:00Z";
const answer = ko ? "- 금요일까지 견적 초안을 보내요.\n- Hana와 센서 두 곳을 비교해요.\n- 화요일에 숫자를 다시 봐요." : "- Send the draft estimate by Friday.\n- Compare the two sensor vendors with Hana.\n- Re-check the numbers on Tuesday.";
const data = fixtureData({
  myNotes,
  memoryIndex: async () => ({ ownerId: "me", entries: [
    { id: "p-hana", kind: "person", name: "Hana Kim", lastAt: now, role: null, org: null },
    { id: "p-jun", kind: "person", name: ko ? "이준호" : "Junho Lee", lastAt: now, role: null, org: null },
    { id: "x-pilot", kind: "project", name: ko ? "온실 파일럿" : "Greenhouse pilot", lastAt: now, role: null, org: null },
  ], promises: [], decisions: [] }),
  memorySearch: async () => ({ claims: [] }),
  createChatThread: async () => ({ id: "note-chat", title: "", createdAt: at, updatedAt: at, messages: [] }),
  sendChatMessage: async (_id, _text, onDelta) => { onDelta(answer); return { id: "a1", role: "assistant", markdown: answer, createdAt: at }; },
  readChatThread: async (id) => ({ id, title: "", createdAt: at, updatedAt: at, messages: [
    { id: "q1", role: "user", markdown: ko ? "요약해 줘" : "Summarize", createdAt: at },
    { id: "a1", role: "assistant", markdown: answer, createdAt: at },
  ] }),
});

const segment: MemorySegment = "notes";
createRoot(document.getElementById("root")!).render(<LanguageProvider><AppearanceProvider>
  <div className="fixture-frame">{scene === "wiki"
    ? <Library data={params.has("withoutNotes") ? { ...data, myNotes: undefined } : data} relay={null} openProfile={() => {}} startWiki />
    : <LibrarySplit><MemoryWiki data={data} initialSegment={segment} /></LibrarySplit>}</div>
</AppearanceProvider></LanguageProvider>);

const until = (find: () => Element | null | undefined) => new Promise<Element>((resolve) => {
  const tick = () => { const el = find(); if (el) resolve(el); else setTimeout(tick, 50); };
  tick();
});
const editorOf = async () => ((await until(() => document.querySelector(".note-prose"))) as HTMLElement & { editor: Editor }).editor;
const click = (el: Element) => (el as HTMLElement).click();

(async () => {
  if (scene === "wiki") {
    await until(() => document.querySelector(".memory-segments"));
  } else if (scene === "capture") {
    const field = await until(() => document.querySelector<HTMLInputElement>(".note-capture input")) as HTMLInputElement;
    await until(() => document.querySelector('[data-note-row="n-todo"]'));
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    setter.call(field, ko ? "내일까지 은행에 전화하기" : "call the bank by tomorrow");
    field.dispatchEvent(new Event("input", { bubbles: true }));
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    // The pill on its way to the "To do" row, frozen mid-flight for the shot.
    const line = await until(() => document.querySelector(".note-captured"));
    const row = document.querySelector('[data-note-row="n-todo"]')!;
    row.setAttribute("data-fresh", "");
    const a = line.getBoundingClientRect(), b = row.getBoundingClientRect();
    const pill = document.createElement("div");
    pill.className = "note-pill";
    pill.textContent = line.textContent;
    pill.style.left = `${a.left + (b.left - a.left) * 0.55}px`;
    pill.style.top = `${a.top + (b.top - a.top) * 0.45 - 30}px`;
    pill.style.transform = "scale(.82)";
    document.body.append(pill);
  } else {
    click(await until(() => document.querySelector('[data-note-row="n-pilot"]')));
    const ed = await editorOf();
    if (scene === "slash") {
      ed.chain().focus().setTextSelection(ed.state.doc.child(0).nodeSize + ed.state.doc.child(1).nodeSize - 1).run();
      ed.commands.splitBlock();
      for (const ch of "/") ed.view.someProp("handleTextInput", (f) => f(ed.view, ed.state.selection.from, ed.state.selection.to, ch, () => ed.state.tr.insertText(ch)));
      if (!document.querySelector(".note-menu")) ed.commands.insertContent("/");
    }
    if (scene === "chat") {
      click(await until(() => document.querySelector(".note-chat-toggle")));
      click(await until(() => [...document.querySelectorAll(".note-chat-quick button")][0]));
      await until(() => document.querySelector(".note-chat-actions"));
    }
    if (scene === "editor") ed.commands.blur();
  }
  await new Promise((r) => setTimeout(r, 400));
  document.body.dataset.ready = "1";
})();
