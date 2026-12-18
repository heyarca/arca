// Proof fixture for the task detail: an untitled run (title comes from its first message)
// with every step state. Params: lang=ko|en, theme=light|dark.
import { createRoot } from "react-dom/client";
import type { EventsPage, HarnessData, RunEvent, RunSummary, WorkflowStep, StepStatus } from "../src/data/harness";
import { Actions } from "../src/screens/actions/ActionsScreen";
import { LanguageProvider } from "../src/strings/language";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(window.location.search);
const ko = params.get("lang") !== "en";
localStorage.setItem("appLanguage", ko ? "ko" : "en");
document.documentElement.dataset.appearance = params.get("theme") ?? "light";
const at = "2026-12-01T09:00:00Z";
const run: RunSummary = { runId: "r1", projectId: "arca", threadId: null, state: "running", lastEventSequence: 9, createdAt: at, updatedAt: at };
const step = (sequence: number, s: WorkflowStep, status: StepStatus): RunEvent => ({ sequence, runId: "r1", at, kind: { type: "workflowStep", step: s, status } });
const events: RunEvent[] = [
  { sequence: 1, runId: "r1", at, kind: { type: "userMessage", text: ko ? "\n- 로그인 화면에서 저장 버튼이 안 눌리는 문제 고치기\n자세한 재현 방법은 아래에 적었어요." : "\n- Fix the save button that does not respond on the login screen\nRepro steps below." } },
  { sequence: 2, runId: "r1", at, kind: { type: "agentMessage", text: ko ? "원인을 찾는 중이에요." : "Looking for the cause." } },
  step(3, "intake", "succeeded"), step(4, "worktree", "succeeded"), step(5, "edit", "running"),
  step(6, "test", "pending"), step(7, "review", "skipped"), step(8, "approval", "failed"),
];
const unused = async (): Promise<never> => { throw { code: "internal", message: "unused" }; };
const harness: HarnessData = {
  listRuns: async () => [{ run, title: null }],
  createRun: unused, getRun: async () => run, postMessage: unused, stopRun: unused, respondApproval: unused,
  subscribe: async (_id, _last, onItem: (page: EventsPage) => void) => { onItem({ type: "snapshot", run, events }); return () => {}; },
} as HarnessData;
createRoot(document.getElementById("root")!).render(
  <LanguageProvider><Actions harness={harness} desktop={{ copyMarkdownCode: async () => {}, openMarkdownLink: async () => {} }} /></LanguageProvider>,
);
const open = setInterval(() => {
  const seg = [...document.querySelectorAll<HTMLButtonElement>("button")].find((x) => x.textContent?.trim() === (ko ? "진행 중" : "Running"));
  seg?.click();
  const card = document.querySelector<HTMLButtonElement>(".swift-run-card");
  if (card) { clearInterval(open); card.click(); }
}, 100);
