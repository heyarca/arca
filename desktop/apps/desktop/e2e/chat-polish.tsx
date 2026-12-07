// Visual proof fixture for the chat polish pass: user messages that draw each of Arca's reactions,
// Arca replies, and (with ?running) a turn in flight. Params: lang=en|ko, running, character=<id>, chatColor=<id>.
// Served by vite like plain-chat.html; screenshots need vitest aliased to a stub (fixtures import it).
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import type { ChatThread } from "../src/data/contract";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(window.location.search);
const lang = params.get("lang") === "ko" ? "ko" : "en";
const at = "2026-12-01T09:00:00Z";
const ko = lang === "ko";
const ask = ko ? ["고마워요", "이거 왜 안 돼요?", "오늘 뭐부터 할까요?", "배포 해줘", "에러 고쳐줘", "ㅋㅋ 대박", "안녕하세요", "지금 상태 알려줘"]
  : ["thanks!", "bug: the build crashes", "what work should I do today?", "ship it", "hello", "lol nice", "love it", "status"];
const reply = ko
  ? "최근 작업 기록과 열린 작업을 보면 **오늘은 12월 20일 데스크톱 베타 준비일**로 쓰는 게 좋아요.\n\n1. **Tauri 앱 현재 상태 확인**\n2. **회의록과 담당자 지정 검증**\n3. 웰니스 탭 레이아웃 스케치\n\n이전 항목은 새 근거가 생기기 전까지 미뤄요."
  : "Based on your latest work log and open Arca tasks, I’d use today as a **readiness day for the Dec 20 Arca desktop beta**:\n\n1. **Check the Tauri app’s current state**\n2. **Verify meeting notes and action assignment**\n3. Sketch the Wellness tab layout\n\nI’d defer older overdue items unless one has a fresh deadline.";
const messages: ChatThread["messages"] = ask.flatMap((text, i) => [
  { id: "q" + i, role: "user" as const, markdown: text, createdAt: at },
  { id: "a" + i, role: "assistant" as const, runId: "run-" + i, markdown: i === ask.length - 1 ? reply : (ko ? "네, 확인했어요." : "Got it."), createdAt: at },
]);
const thread: ChatThread = { id: "polish", title: ko ? "오늘 할 일" : "Plan my day", createdAt: at, updatedAt: at, status: params.has("running") ? "running" : "idle", messages };
const data = fixtureData({
  copyMarkdownCode: async (text) => { sessionStorage.setItem("chatPolishCopy", text); },
  talk: { prepare: async () => {}, recognize: async () => ({ text: "", language: "en" }), speak: async () => {}, stopVoice: async () => {}, onSpeaking: () => () => {} },
  listChatThreads: async () => [{ ...thread, messages: [] }], readChatThread: async () => thread,
  stopChatRun: async () => {}, sendFollowUp: async () => {},
});
localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("appLanguage", lang);
if (params.get("character")) localStorage.setItem("arcaCharacterColor", params.get("character")!);
if (params.get("chatColor")) localStorage.setItem("arcaChatColor", params.get("chatColor")!);
createRoot(document.getElementById("root")!).render(<App data={data} />);
const open = setInterval(() => { const b = [...document.querySelectorAll("button")].find((x) => x.textContent?.includes(thread.title)); if (b) { clearInterval(open); b.click(); } }, 100);
