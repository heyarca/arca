// Proof fixture for the Connect messenger (screenshots in docs/connect/). Synthetic data only.
// Served by vite like plain-chat.html:  /e2e/connect.html?lang=ko&appearance=dark&view=thread&wear=1
//   view = list | thread | peer | me      wear = 1 puts a hat, glasses, held item and badge on my Arca
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";
import "../../electron/src/renderer/shell.css";

const params = new URLSearchParams(window.location.search);
localStorage.clear();
localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("appLanguage", params.get("lang") === "ko" ? "ko" : "en");
if (params.get("appearance")) localStorage.setItem("arcaAppearance", params.get("appearance")!);
if (params.get("wear")) {
  localStorage.setItem("arcaWardrobe", JSON.stringify({ hat: "beanie", glasses: "round", held: "coffee", badge: "meadow" }));
  localStorage.setItem("arcaCharacterColor", "arca");
  localStorage.setItem("arcaTrainerCard", JSON.stringify({ building: params.get("lang") === "ko" ? "회의록에서 약속을 뽑는 앱" : "An app that pulls promises out of meetings", skills: ["recording", "brief"] }));
}
const at = "2026-12-01T09:00:00Z";
const data = fixtureData({
  listChatThreads: async () => [{ id: "t1", title: params.get("lang") === "ko" ? "릴리스 노트 정리" : "Release notes", createdAt: at, updatedAt: at, messages: [] }],
  brainPeople: async () => [{ id: "p1", name: params.get("lang") === "ko" ? "김여준" : "Yeo Joonho", openPromises: 2 }, { id: "p2", name: params.get("lang") === "ko" ? "박서연" : "Sarah Lim", openPromises: 0 }],
  skillCatalog: async () => [
    { id: "recording", nameKo: "녹음", nameEn: "Recording", blurbKo: "회의를 녹음해요", blurbEn: "Record a meeting", requirement: { kind: "none" }, tryPromptKo: null, tryPromptEn: null },
    { id: "brief", nameKo: "아침 브리핑", nameEn: "Daily brief", blurbKo: "", blurbEn: "", requirement: { kind: "none" }, tryPromptKo: null, tryPromptEn: null },
    { id: "email", nameKo: "메일 초안", nameEn: "Email drafts", blurbKo: "", blurbEn: "", requirement: { kind: "none" }, tryPromptKo: null, tryPromptEn: null },
  ],
  promiseCounts: async () => ({ open: 3, done: 11, broken: 0, snoozed: 0 }),
  chatActivityDays: async () => {
    const days: string[] = [];
    for (let i = 0; i < 9; i++) { const d = new Date(); d.setDate(d.getDate() - i); days.push(`${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`); }
    return days;
  },
});
createRoot(document.getElementById("root")!).render(<App data={data} />);
const view = params.get("view") ?? "list";
const wait = (test: () => HTMLElement | null | undefined, then: (el: HTMLElement) => void) => {
  const timer = setInterval(() => { const el = test(); if (el) { clearInterval(timer); then(el); } }, 80);
};
const byText = (selector: string, text: string) => [...document.querySelectorAll<HTMLElement>(selector)].find((el) => el.textContent?.includes(text) || el.getAttribute("aria-label")?.includes(text));
wait(() => document.querySelector<HTMLElement>(".primary-nav .nav-button[aria-label='Connect'], .primary-nav .nav-button[aria-label='연결']"), (nav) => {
  nav.click();
  if (view === "list") return;
  if (view === "me") { wait(() => document.querySelector<HTMLElement>(".cm-me"), (me) => me.click()); return; }
  wait(() => document.querySelector<HTMLElement>(".cm-row"), (row) => {
    row.click();
    if (view === "peer") wait(() => document.querySelector<HTMLElement>(".cm-head-who"), (who) => who.click());
    if (view === "share") wait(() => document.querySelector<HTMLElement>(".cm-attach"), (button) => button.click());
    if (view === "ask") wait(() => byText(".cm-head-actions button", params.get("lang") === "ko" ? "부탁" : "Ask"), (button) => button.click());
  });
});
