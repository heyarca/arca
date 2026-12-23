// Visual proof fixture for the chat: everything that can stand between and under its messages.
// Params: view=main (the main chat with the work it handed off and a split it proposes), view=work
// (a project chat with its work log, changed files, and what waits on the person) or view=reactions (every
// reaction Arca has), running, lang=en|ko, theme=light|dark, character=<id>, chatColor=<id>.
// Served by vite with e2e/polish-1204.vite.config.ts. chat-dictate-electron.mjs gives it a real speech model.
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import type { CaptainTask, ChatActivity, ChatThread, ThreadMap } from "../src/data/contract";
import { saveSpot } from "../src/data/places";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(window.location.search);
const ko = params.get("lang") === "ko";
const running = params.has("running");
const at = new Date(Date.now() - 12 * 60_000).toISOString();
const say = (id: string, role: "user" | "assistant", markdown: string, more: Partial<ChatThread["messages"][number]> = {}) =>
  ({ id, role, markdown, createdAt: at, runId: "run", ...more });
const split = "```arca-split\n" + JSON.stringify({ title: ko ? "가입 화면 새로 만들기" : "Rework the signup page", tasks: [
  { title: ko ? "이메일 확인 API" : "Email check API", task: ko ? "주소를 저장하기 전에 확인하는 API를 만들어요." : "Add the endpoint that checks an address before it is saved.", project: "beta-site", kind: "routine" },
  { title: ko ? "가입 폼" : "Signup form", task: ko ? "에러를 입력칸 아래에 보여주는 폼으로 바꿔요." : "Redo the form so an error stands under its field.", project: "beta-site", kind: "ui", after: [0] },
] }) + "\n```";
const main: ChatThread = { id: "main", title: "Arca", isMain: true, createdAt: at, updatedAt: at, status: "idle", messages: [
  say("m1", "assistant", ko ? "디자인팀 회의에서 **베타 초대 메일**을 오늘까지 보내기로 했어요.\n\n초안을 써 둘까요?" : "In the design meeting you said the **beta invites** go out today.\n\nShould I write a first draft?",
    { runId: null, reasons: [{ kind: "recording", title: ko ? "디자인 회의" : "Design meeting", outcome: "notes" }] }),
  say("m2", "user", ko ? "응. 다운로드 버튼도 같이 고쳐줘" : "Yes. Fix the download button too"),
  say("m3", "assistant", ko ? "둘 다 시작했어요. 끝나면 여기서 말할게요." : "I started both and will tell you here when they are done."),
  say("m4", "user", ko ? "가입 화면도 새로 만들고 싶어" : "I also want to rework the signup page", { runId: "run2" }),
  say("m5", "assistant", (ko ? "두 부분으로 나누면 좋겠어요." : "I would do it in two parts.") + "\n\n" + split, { runId: "run2" }),
] };
const task = (title: string, emoji: string, status: CaptainTask["status"], more: Partial<CaptainTask> = {}): CaptainTask =>
  ({ title, emoji, status, projectId: "p", provider: "codex", model: "gpt-6.2-sol", threadId: "work", summary: null, commit: null, after: [], startedAt: at, endedAt: null, needsYou: false, step: null, ...more });
const map: ThreadMap = { threads: [], overlaps: [], models: { routine: { provider: "codex", model: "gpt-6.2-sol" }, ui: { provider: "claudeAgent", model: "claude-sonnet-5-5" } },
  captain: [{ id: "tasks", mainThreadId: "main", title: "", createdAt: at, replyId: "m3", tasks: [
    task(ko ? "베타 초대 메일 초안" : "Draft the beta invites", "✉️", "running", { step: { type: "file_change", detail: "invites/en.md" } }),
    task(ko ? "다운로드 버튼 고치기" : "Fix the download button", "🔧", "running", { needsYou: true }),
    task(ko ? "지난 초대 명단 정리" : "Clean up the last invite list", "📋", "done", { endedAt: at }),
    task(ko ? "예약 발송 확인" : "Check the scheduled send", "⏰", "failed", { endedAt: at }),
  ] }] };
const row = (id: string, type: ChatActivity["type"], detail: string, more: Partial<ChatActivity> = {}): ChatActivity => ({ id, runId: "run", type, detail, status: "completed", ...more });
const work: ChatThread = { id: "work", title: ko ? "다운로드 버튼이 지난달 빌드로 연결돼요. 고쳐줘." : "The download button goes to last month’s build. Fix it.",
  createdAt: at, updatedAt: at, status: running ? "running" : "idle", projectId: "p", activeRunId: running ? "run" : null, activeRunStartedAt: at,
  messages: [
    say("w1", "user", ko ? "다운로드 버튼이 지난달 빌드로 연결돼요. 고쳐줘." : "The download button goes to last month’s build. Fix it."),
    ...(running ? [] : [say("w2", "assistant", ko ? "버튼이 고정된 파일 이름을 가리키고 있었어요. 이제 최신 릴리스를 따라가요." : "The button pointed at a fixed file name. It now follows the latest release.")]),
  ],
  activity: [row("s", "file_search", "latest.dmg"), row("c", "command_execution", "pnpm test download", { exitCode: 0, hasOutput: true }),
    row("f", "file_change", "site/download.ts", { additions: 12, deletions: 4 }), row("x", "command_execution", "pnpm lint", { status: "failed", exitCode: 1 }),
    row("t", "todo_list", "", { status: running ? "running" : "completed", steps: [{ text: "Find the link", status: "completed" }, { text: "Follow the latest release", status: running ? "running" : "completed" }] })],
  ...(running ? {} : {
    changes: [{ path: "site/download.ts", additions: 12, deletions: 4 }, { path: "site/download.test.ts", additions: 31, deletions: 0 }],
    asks: [["Fix the button", "kept"], ["Add a test", "open"]].map(([action, state], i) => ({ id: "ask" + i, threadId: "work", messageId: "w1", action: action!, doneWhen: "", quote: "",
      state: state as "kept" | "open", evidence: null, reason: null, missing: null, dueLocalDate: null, createdAt: 0, overdue: false })),
    pendingApprovals: [{ requestId: "a", kind: "command", prompt: "git push origin fix-download", options: [{ decision: "accept" }, { decision: "acceptForSession" }, { decision: "decline" }] }],
    pendingQuestions: [{ requestId: "q", questions: [{ id: "q1", header: "Release", question: ko ? "어느 채널을 따라갈까요?" : "Which channel should it follow?", multiSelect: false,
      options: [{ label: "Stable", description: "The build everyone gets" }, { label: "Beta", description: "The build the design team tries" }] }] }],
  }) };
// One message for each of Arca's reactions, in the order of data/reaction.ts, and one that none fits.
const reactions: ChatThread = { id: "reactions", title: ko ? "반응" : "Reactions", createdAt: at, updatedAt: at, status: "idle",
  messages: (ko ? ["고마워요", "안녕하세요", "에러 고쳐줘", "배포 해줘", "ㅋㅋ 그러네", "완벽해요", "오늘 뭐부터 할까요?", "지금 상태 알려줘"]
    : ["thanks!", "hello", "the build crashes with an error", "ship it", "lol", "love it", "what should I do today?", "status"])
    .map((text, i) => say("r" + i, "user", text)) };
const threads = [main, work, reactions];
const speech = (window as { polishSpeech?: { recognize(pcm: ArrayBuffer): Promise<{ text: string; language: string }> } }).polishSpeech;
const data = fixtureData({
  copyMarkdownCode: async (text) => { sessionStorage.setItem("chatPolishCopy", text); },
  talk: { prepare: async () => {}, recognize: async (audio) => speech ? speech.recognize(await audio.arrayBuffer()) : { text: "", language: "en" }, speak: async () => {}, stopVoice: async () => {}, onSpeaking: () => () => {} },
  listChatThreads: async () => threads.map((thread) => ({ ...thread, messages: [] })), readChatThread: async (id) => threads.find((thread) => thread.id === id)!,
  listProjects: async () => [{ id: "p", title: "beta-site", workspaceRoot: "/work/beta-site", canWorktree: true }],
  threadMap: async () => map, startCaptainSplit: async () => { throw new Error("fixture"); },
  workOutput: async () => ({ output: "✓ download.test.ts (3 tests)", exitCode: 0 }),
  threadDiff: async () => ({ diff: "", repositories: [] }), openInEditor: async () => {}, revealInFinder: async () => {}, listFiles: async () => ({ entries: [], truncated: false }),
  actOnAsk: async () => {}, respondApproval: async () => {}, answerQuestion: async () => {}, dismissQuestion: async () => {},
  stopChatRun: async () => {}, sendFollowUp: async () => {}, forkChatThread: async () => ({ id: "work" }),
});
localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("arcaMemoryImportOffer", "dismissed");
localStorage.setItem("arcaPhoneOfferDismissed", "1");
localStorage.setItem("appLanguage", ko ? "ko" : "en");
saveSpot({ place: "agent", wiki: false, thread: params.get("view") ?? "main" });
if (params.get("theme")) localStorage.setItem("arcaAppearance", params.get("theme")!);
if (params.get("character")) localStorage.setItem("arcaCharacterColor", params.get("character")!);
if (params.get("chatColor")) localStorage.setItem("arcaChatColor", params.get("chatColor")!);
createRoot(document.getElementById("root")!).render(<App data={data} />);
