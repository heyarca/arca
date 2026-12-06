// Proof fixture for World's office: a busy scene (every role and pose, three projects, a sub-agent, one without a project)
// or the empty one. ?lang=ko|en &theme=light|dark &scene=busy|empty &flip=<ms> (after that long, one working agent
// starts waiting for me and a resting one starts working, so the hops can be seen).
import { createRoot } from "react-dom/client";
import { World } from "../src/screens/World";
import type { ChatThread, DesktopData, WorldAgent, WorldDepartment } from "../src/data/contract";
import { LanguageProvider } from "../src/strings/language";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";

const params = new URLSearchParams(window.location.search);
const lang = params.get("lang") ?? "en";
const ko = lang === "ko";
const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const a = (id: string, title: string, role: WorldAgent["role"], status: WorldAgent["status"], model: string, provider: string, minutes: number, parentId: string | null = null, lastLine = ""): WorldAgent =>
  ({ id, title, model, provider, role, status, startedAt: ago(minutes), updatedAt: ago(1), parentId, lastLine });
const busy: WorldDepartment[] = [
  { id: "app", title: ko ? "Arca 앱" : "Arca app", agents: [
    a("1", ko ? "로그인 반복 고치기" : "Fix the sign-in loop", "builder", "working", "claude-opus-5-5", "claudeAgent", 23, null, ko ? "세션 토큰 갱신 경로를 찾았어요." : "Found the token refresh path."),
    a("2", ko ? "변경 사항 리뷰" : "Review the diff", "reviewer", "working", "gpt-6.2-astra", "codex", 7, "1", ko ? "테스트 3개가 빠졌어요." : "Three tests are missing."),
    a("3", ko ? "빌드 78 배포" : "Ship build 78", "ops", "approval", "gpt-6.2-sol", "codex", 41, null, ko ? "TestFlight 업로드 승인을 기다려요." : "Waiting to upload to TestFlight."),
    a("4", ko ? "릴리스 노트 초안" : "Release notes draft", "builder", "done", "claude-sonnet-5-5", "claudeAgent", 12),
    a("5", ko ? "벤치마크 정리" : "Collect benchmarks", "researcher", "idle", "gemini-3-pro", "gemini", 90),
  ] },
  { id: "video", title: ko ? "런칭 영상" : "Launch video", agents: [
    a("6", ko ? "인트로 렌더링" : "Render the intro", "content", "working", "claude-sonnet-5-5", "claudeAgent", 9),
    a("7", ko ? "자막 점검" : "Check the captions", "reviewer", "failed", "claude-haiku-5-5", "claudeAgent", 30),
    a("8", ko ? "썸네일 리서치" : "Thumbnail research", "researcher", "working", "gemini-3-pro", "gemini", 4),
  ] },
  { id: "site", title: ko ? "홈페이지" : "Website", agents: [
    a("9", ko ? "가격 페이지 만들기" : "Build the pricing page", "builder", "working", "gpt-6.2-sol", "codex", 15),
    a("10", ko ? "배포 점검" : "Deploy check", "ops", "idle", "claude-haiku-5-5", "claudeAgent", 120),
  ] },
  { id: "loose", title: null, agents: [
    a("11", ko ? "이사 견적 비교" : "Compare moving quotes", "researcher", "working", "claude-sonnet-5-5", "claudeAgent", 6),
  ] },
];
const said: Record<string, [string, string][]> = {
  "1": [["user", ko ? "로그인이 계속 풀려요. 원인 찾아서 고쳐 줘요." : "Sign-in keeps dropping. Find out why and fix it."],
    ["assistant", ko ? "세션 토큰 갱신 경로를 찾았어요. `refreshToken`이 만료 직전에 두 번 불려요." : "Found the token refresh path. `refreshToken` fires twice right before expiry."],
    ["assistant", ko ? "중복 호출을 막는 잠금을 넣고 테스트를 돌리는 중이에요." : "Adding a lock against the double call and running the tests now."]],
};
const thread = (id: string): ChatThread => ({ id, title: id, createdAt: ago(60 * 24 * 3), updatedAt: ago(3), messages: [{ id: id + "m", role: "user", markdown: "hi", createdAt: ago(60 * 24 * 3) }] });
const flipAt = Date.now() + Number(params.get("flip") ?? Infinity);
const flipped = () => Date.now() >= flipAt;
const flip = (departments: WorldDepartment[]) => departments.map((d) => ({ ...d, agents: d.agents.map((x) => x.id === "1" ? { ...x, status: "approval" as const } : x.id === "10" ? { ...x, status: "working" as const } : x) }));
// Not fixtureData: that module pulls in vitest, which a browser page cannot load. World reads only these.
const data = {
  listChatThreads: async () => ["a", "b", "c", "d"].map(thread),
  readChatThread: async (id: string) => ({ ...thread(id), messages: (said[id] ?? [["user", ko ? "진행 상황 알려 줘요" : "How is it going?"]]).map(([role, markdown], i) => ({ id: `${id}-${i}`, role, markdown, createdAt: ago(5 - i) })) }),
  sendChatMessage: async () => new Promise(() => {}),
  stopChatRun: async () => {},
  worldAgents: async () => params.get("scene") === "empty" ? [] : flipped() ? flip(busy) : busy,
} as unknown as DesktopData;
localStorage.setItem("appLanguage", lang);
document.documentElement.dataset.appearance = params.get("theme") ?? "light";
function View() { return <LanguageProvider><World data={data} onOpen={() => {}} /></LanguageProvider>; }
createRoot(document.getElementById("root")!).render(<View />);
