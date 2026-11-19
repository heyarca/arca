import type { MaxEventRow } from "./types.ts";
import type { Project } from "./router.ts";

export function ledgerLinesFor(p: Project, ledgerText: string): string[] {
  const keys = new Set([p.id, p.name, ...p.aliases].map((key) => key.trim().toLowerCase()).filter(Boolean));
  return ledgerText.split("\n")
    .filter((line) => {
      const [time, , project] = line.split(" | ");
      return /^- \d{4}-\d{2}-\d{2}/.test(time) && keys.has(project?.trim().toLowerCase());
    })
    .sort((a, b) => b.split(" | ", 1)[0].localeCompare(a.split(" | ", 1)[0]))
    .slice(0, 20);
}

export function statusContext(projectId: string, events: MaxEventRow[], ledgerLines: string[]) {
  const mine = events.filter((e) => e.projectId === projectId).slice(-30);
  const ev = mine.map((e) => `[${e.createdAt.slice(0, 16)}] ${e.kind}: ${String(e.payload.text ?? e.payload.result ?? "").slice(0, 300)}`).join("\n");
  const prompt = `아래 기록만 근거로 "${projectId}" 프로젝트가 어디까지 왔는지 한국어로 짧게 답한다. 결정, 진행 중인 것, 남은 결재를 나눠 쓴다. 기록에 없는 건 모른다고 쓴다.
이벤트:
${ev || "(없음)"}
원장:
${ledgerLines.join("\n") || "(없음)"}`;
  return { prompt, refs: [...mine.map((e) => `event:${e.id}`), ...ledgerLines.map((l) => `ledger:${l.slice(0, 80)}`)] };
}
