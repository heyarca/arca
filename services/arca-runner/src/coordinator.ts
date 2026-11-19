import { createHash } from "node:crypto";
import { relayStatus, type StatusEvent } from "./status.ts";
import type { MaxEventInput, MaxEventRow } from "./types.ts";

type Deps = { scope: string; post: (e: MaxEventInput) => Promise<unknown>; history: () => readonly StatusEvent[] };
const PROJECT_STATUS = /^\/status[ \t]+([a-z0-9][a-z0-9_-]{0,63})$/;

export class Coordinator {
  private d: Deps;
  constructor(d: Deps) { this.d = d; }

  async handle(e: MaxEventRow): Promise<void> {
    if (e.kind !== "user_msg") return;
    const respond = (kind: "ack" | "agent_msg", payload: Record<string, unknown>, projectId?: string) =>
      this.d.post({ kind, actor: "coordinator", projectId, payload: { forId: e.id, ...payload }, clientId: `runner:${createHash("sha256").update(JSON.stringify([this.d.scope, e.id, kind])).digest("hex").slice(0, 57)}` });
    await respond("ack", {});

    const text = typeof e.payload.text === "string" ? e.payload.text.trim() : "";
    const project = PROJECT_STATUS.exec(text)?.[1];
    if (project) {
      await respond("agent_msg", { text: relayStatus(project, this.d.history()) }, project);
    } else if (text === "/status") {
      await respond("agent_msg", { text: "러너가 연결되어 있어요. /status 프로젝트ID로 릴레이 작업 기록을 확인할 수 있어요." });
    } else {
      // Relay fields never authorize a local action, including requests marked approved by a client.
      await respond("agent_msg", { text: "이 대화에서는 맥의 파일을 읽거나 작업을 실행할 수 없어요. 작업이 필요하면 맥에서 직접 확인하고 진행해 주세요. 릴레이 상태 확인: /status" });
    }
  }
}
