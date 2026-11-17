import type { Llm } from "./llm.ts";
export type Project = { id: string; name: string; aliases: string[]; summary: string };

export function routePrompt(text: string, projects: Project[]): string {
  const list = projects.map((p) => `- ${p.id}: ${p.name} (${p.aliases.join(", ")}) — ${p.summary}`).join("\n");
  return `너는 메시지를 프로젝트에 분류한다. JSON 한 줄만 출력한다.
형식: {"projectId": "<아래 id 중 하나 또는 null>", "confidence": 0~1, "mode": "answer" | "work"}
mode는 짧게 답할 수 있으면 "answer", 코드·파일·배포·조사처럼 몇 분 이상 걸리면 "work".
프로젝트:
${list}
메시지: ${text}`;
}

export function parseRoute(raw: string, projects: Project[]) {
  const m = raw.match(/\{[\s\S]*\}/);
  try {
    const j = JSON.parse(m ? m[0] : "");
    const id = projects.some((p) => p.id === j.projectId) ? (j.projectId as string) : null;
    const confidence = typeof j.confidence === "number" ? Math.max(0, Math.min(1, j.confidence)) : 0;
    return { projectId: id, confidence, mode: j.mode === "work" ? ("work" as const) : ("answer" as const) };
  } catch {
    return { projectId: null, confidence: 0, mode: "answer" as const };
  }
}

export async function route(text: string, projects: Project[], llm: Llm) {
  return parseRoute(await llm(routePrompt(text, projects), "haiku"), projects);
}
