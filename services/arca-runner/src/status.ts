import type { MaxEventRow } from "./types.ts";

export function ledgerLinesFor(p: { id: string; name: string; aliases: readonly string[] }, ledgerText: string): string[] {
  const keys = new Set([p.id, p.name, ...p.aliases].map((key) => key.trim().toLowerCase()).filter(Boolean));
  return ledgerText.split("\n")
    .filter((line) => {
      const [time, , project] = line.split(" | ");
      return /^- \d{4}-\d{2}-\d{2}/.test(time) && keys.has(project?.trim().toLowerCase());
    })
    .sort((a, b) => b.split(" | ", 1)[0].localeCompare(a.split(" | ", 1)[0]))
    .slice(0, 20);
}

export type StatusEvent = {
  projectId: string;
  workerId: string;
  kind: "worker_started" | "worker_done";
};

export function statusEvent(event: MaxEventRow): StatusEvent | null {
  if ((event.kind !== "worker_started" && event.kind !== "worker_done") || !event.projectId || event.projectId.length > 64) return null;
  const workerId = event.payload.workerId;
  if (typeof workerId !== "string" || workerId.length === 0 || workerId.length > 64) return null;
  return { projectId: event.projectId, workerId, kind: event.kind };
}

/** Status uses relay metadata already visible in this account's feed, not text, files, or local ledger data. */
export function relayStatus(projectId: string, events: readonly StatusEvent[]): string {
  const runs = new Map<string, StatusEvent["kind"]>();
  for (const { projectId: eventProject, workerId, kind } of events) {
    if (eventProject === projectId && (kind === "worker_done" || !runs.has(workerId))) runs.set(workerId, kind);
  }
  if (runs.size === 0) return "최근 릴레이 기록에 이 프로젝트의 작업이 없어요.";
  const finished = [...runs.values()].filter((kind) => kind === "worker_done").length;
  return `최근 릴레이 기록: 종료된 작업 ${finished}개, 종료 기록이 없는 작업 ${runs.size - finished}개. 맥의 실제 실행 상태는 확인할 수 없어요.`;
}
