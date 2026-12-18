// Proof fixture for Actions: synthetic to-dos, a week of numbers and a ready recap, in the real shell.
// Params: lang=ko|en, theme=light|dark, view=place|recap, card=0..7, width=<px> (the split follows the window).
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import type { ActionsApi, KeptPromise, RecapDoc } from "../src/data/actionsApi";
import type { ChatThread } from "../src/data/contract";
import type { HarnessData } from "../src/data/harness";
import type { MemoryIndex, MemoryPromise } from "../src/data/memory";
import { fixtureData, identity, relayConnection, snapshot } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";

const params = new URLSearchParams(window.location.search);
const ko = params.get("lang") !== "en";
const view = params.get("view") ?? "place";
localStorage.setItem("appLanguage", ko ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") ?? "light");
localStorage.setItem("arcaQuestPanel", "closed");
localStorage.removeItem("arcaTodoSnooze");
if (params.get("split")) localStorage.setItem("arcaActionsSplit", params.get("split")!); else localStorage.removeItem("arcaActionsSplit");

const T = (en: string, kr: string) => (ko ? kr : en);
const pad = (n: number) => String(n).padStart(2, "0");
const now = new Date();
const dayOf = (offset: number) => { const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + offset); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`; };
const at = (daysAgo: number, hour = 10) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - daysAgo, hour).getTime();
const iso = (daysAgo: number, hour = 10) => new Date(at(daysAgo, hour)).toISOString();
const source = (daysAgo: number, title: string, quote: string) => ({ eventId: `e${daysAgo}${title}`, channel: "recording" as const, occurredAt: at(daysAgo), threadId: null, meetingId: `m-${daysAgo}`, title, quote, before: "", after: "" });

const people = [["hana", T("Hana Kim", "김하나")], ["leo", T("Leo Park", "박준")], ["sara", T("Sara Lee", "이서연")]] as const;
const promise = (id: string, action: string, extra: Partial<MemoryPromise> = {}): MemoryPromise => ({
  id, action, promisorId: "me", beneficiaryId: "hana", projectIds: [], status: "open", dueAt: null, dueLocalDate: null, dueTimezone: "Asia/Seoul", source: null, ...extra,
});
const index: MemoryIndex = {
  ownerId: "me", decisions: [],
  entries: people.map(([id, name]) => ({ id, kind: "person" as const, name, lastAt: at(1), role: null, org: null })),
  promises: [
    promise("p1", T("Send Hana the price list", "하나 님께 가격표 보내기"), { dueLocalDate: dayOf(-2), source: source(5, T("Pop-up sync", "팝업 회의"), "") }),
    promise("p2", T("Confirm the venue deposit", "장소 보증금 확인하기"), { beneficiaryId: "sara", dueLocalDate: dayOf(0), source: source(3, T("Venue call", "장소 통화"), "") }),
    promise("p3", T("Share the pitch deck with Leo", "준 님께 투자 덱 공유하기"), { beneficiaryId: "leo", dueLocalDate: dayOf(0), source: source(2, T("Investor call", "투자자 통화"), "") }),
    promise("p4", T("Review the onboarding copy", "온보딩 문구 검토하기"), { beneficiaryId: "me", dueLocalDate: dayOf(2), source: source(1, T("Design sync", "디자인 회의"), "") }),
    promise("p5", T("Book the photographer", "사진작가 예약하기"), { beneficiaryId: "me", dueLocalDate: dayOf(3) }),
    promise("p6", T("Draft the launch post", "출시 글 초안 쓰기"), { beneficiaryId: "me", dueLocalDate: dayOf(12) }),
    promise("p7", T("Introduce Leo to the studio", "준 님께 스튜디오 소개하기"), { beneficiaryId: "leo", source: source(0, T("Coffee with Leo", "준 님과 커피"), "") }),
    promise("p8", T("Order the sample boxes", "샘플 박스 주문하기"), { beneficiaryId: "me", status: "snoozed", snoozeUntil: Date.now() + 86_400_000 }),
    promise("o1", T("Hana sends the floor plan", "하나 님이 도면 보내기"), { promisorId: "hana", beneficiaryId: "me", dueLocalDate: dayOf(1) }),
    promise("o2", T("Sara confirms the date", "서연 님이 날짜 확정하기"), { promisorId: "sara", beneficiaryId: "me", dueLocalDate: dayOf(-1) }),
  ],
};
const kept: KeptPromise[] = [
  { id: "k1", action: "x", closedAt: at(0, 9), byUser: true, withId: "hana", withName: people[0][1], arca: false, source: source(8, "x", "") },
  { id: "k2", action: "y", closedAt: at(1, 15), byUser: true, withId: "leo", withName: people[1][1], arca: false, source: source(7, "y", "") },
  { id: "k3", action: "z", closedAt: at(2, 11), byUser: false, withId: null, withName: null, arca: true, source: null },
  { id: "k4", action: "w", closedAt: at(8, 11), byUser: true, withId: "sara", withName: people[2][1], arca: false, source: null },
];
const meetings = [0, 1, 1, 2, 3, 4, 8, 9, 10].map((d, i) => ({ id: `m${i}`, createdAt: at(d, 10 + (i % 4)), phase: "complete" as const,
  title: [T("Pop-up sync", "팝업 회의"), T("Investor call", "투자자 통화"), T("Design sync", "디자인 회의")][i % 3]!, tldr: null,
  durationMs: (25 + i * 7) * 60_000, people: [people[i % 3]![1]], projects: [i % 3 === 1 ? T("Seed round", "시드 투자") : T("Pop-up", "팝업")], provider: null, model: null }));
const threads = [0, 0, 1, 1, 2, 3, 3, 9, 10].map((d, i) => ({ id: `t${i}`, title: `Chat ${i}`, projectTitle: [T("Pop-up", "팝업"), T("Arca app", "Arca 앱"), T("Seed round", "시드 투자")][i % 3], createdAt: iso(d), updatedAt: iso(d), messages: [] })) as unknown as ChatThread[];
const recap: RecapDoc = {
  v: 1, id: "week-fixture", kind: "week", start: dayOf(-13), end: dayOf(-7), createdAt: Date.now(), lang: ko ? "ko" : "en",
  stats: { meetings: 7, meetingMinutes: 214, chats: 23, people: 9, kept: 5, made: 8, open: 3, activeDays: 6 },
  people: [{ name: people[0][1], count: 5 }, { name: people[1][1], count: 3 }, { name: people[2][1], count: 2 }],
  project: { name: T("Pop-up", "팝업"), count: 11 },
  quote: { text: T("The pop-up opens on December 5, and we keep it to one room.", "팝업은 12월 5일에 열고, 공간은 한 곳으로 줄이기로 했다."), from: T("Pop-up sync", "팝업 회의") },
  line: T("A pop-up week: seven meetings, five promises kept, one date settled.", "팝업에 집중한 한 주. 회의 7번, 약속 5개를 지켰고 오픈 날짜도 정했어요."),
};
const older = (kind: RecapDoc["kind"], id: string, lineEn: string, lineKo: string): RecapDoc => ({ ...recap, id, kind, line: T(lineEn, lineKo), start: dayOf(-3), end: dayOf(-3) });
const api: ActionsApi = {
  asks: async () => [{ id: "a0", threadId: "t0", messageId: "m", action: T("Ask what's on the user's plate today, then give a short plan for the day", "오늘 할 일을 물어보고 하루 계획 짜기"), doneWhen: "", quote: "", state: "open", evidence: null, reason: null, dueLocalDate: dayOf(-2), createdAt: at(3), overdue: true }, { id: "a1", threadId: "t0", messageId: "m", action: T("Fix the save button on the login screen", "로그인 화면 저장 버튼 고치기"), doneWhen: "", quote: "", state: "open", evidence: null, reason: null, dueLocalDate: dayOf(0), createdAt: at(0), overdue: false }],
  actOnAsk: async () => {}, addTodo: async () => index.promises[0]!, changePromise: async () => index.promises[0]!,
  kept: async () => kept, recaps: async () => [{ id: recap.id, doc: recap }, { id: "day-g", doc: { ...older("day", "day-g", "Two meetings with five people, eight promises made, and a weekly sync set.", "회의 두 번, 사람 다섯 명, 약속 여덟 개."), start: dayOf(-1), end: dayOf(-1) } }, { id: "day-f", doc: older("day", "day-f", "A quiet day with two calls.", "전화 두 통으로 차분했던 하루.") }],
  saveRecap: async () => {}, recapLine: async () => ({ line: null, deferred: false }),
};
const harness = { listRuns: async () => [{ title: T("Approve the push to main", "main에 푸시 승인하기"), run: { runId: "r1", state: "awaitingApproval", projectId: "arca-app", threadId: null, createdAt: iso(0), updatedAt: iso(0), lastEventSequence: 1 } }] } as unknown as HarnessData;
const data = fixtureData({
  signInState: async () => snapshot({ status: "linked", identity }, { relayGeneration: 3, ownerGeneration: 1 }),
  restoreRelay: async () => ({ generation: 3, value: relayConnection }),
  memoryIndex: async () => index, memorySearch: async () => ({ claims: [] }),
  memoryEntity: async (id) => ({ entity: { id, kind: "person", name: id }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
  memoryDays: async () => ({ days: [] }),
  listChatThreads: async () => threads,
  chatActivityDays: async () => [0, 1, 2, 3, 5].map((d) => dayOf(-d)),
  localMeetings: { list: async () => ({ meetings, promises: [] }), detail: async () => { throw new Error("unused"); }, import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false },
  actions: api,
  memoryGraph: async () => ({ nodes: [{ id: "i1", label: "x", kind: "insight", createdAt: iso(1), source: "meeting", text: T("Your meetings bunch up on Tuesday afternoons. Moving two frees a two-hour focus block.", "회의가 화요일 오후에 몰려요. 두 개만 옮기면 두 시간 집중 시간이 생겨요.") }], edges: [] }),
});

createRoot(document.getElementById("root")!).render(<App data={data} harness={harness} />);

const press = (target: Element | Window, key: string) => target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
let tries = 0;
const drive = setInterval(() => {
  if (++tries > 100) clearInterval(drive);
  const nav = [...document.querySelectorAll<HTMLButtonElement>(".primary-nav .nav-button")][2];
  if (!document.querySelector(".actions-place")) { nav?.click(); return; }
  if (view !== "recap") { clearInterval(drive); return; }
  const row = document.querySelectorAll<HTMLButtonElement>(".recap-row")[Number(params.get("row") ?? 0)];
  if (!row) return;
  row.click();
  clearInterval(drive);
  setTimeout(() => {
    const story = document.querySelector<HTMLElement>(".recap-story");
    for (let i = 0; i < Number(params.get("card") ?? 0); i++) if (story) press(story, "ArrowRight");
  }, 50);
}, 100);
