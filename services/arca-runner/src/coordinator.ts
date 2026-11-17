import { randomUUID } from "node:crypto";
import type { Llm } from "./llm.ts";
import type { WorkerEngine } from "./engine.ts";
import type { Step } from "./stream.ts";
import { route, type Project } from "./router.ts";
import { statusContext, ledgerLinesFor } from "./status.ts";
import { isOutward } from "./guard.ts";
import { ledgerLine } from "./ledger.ts";
import type { MaxEventInput, MaxEventRow } from "./types.ts";

type Deps = { post: (e: MaxEventInput) => Promise<unknown>; llm: Llm; engine: WorkerEngine; projects: () => Project[]; repoOf: (id: string) => string | null; history: () => MaxEventRow[]; ledgerText: () => string; maxWorkers?: number;
  /** Voice and Slack tasks: one CORE ledger-outbox line each. Voice also gets a completion notice (Slack sees the result in its thread). */
  ledger?: (line: string) => void; notify?: (text: string) => Promise<void> };
const ARTIFACT = /(?:^|[\s`'"(])(\/[^\s`'")]+\.(?:pdf|png|jpg|html))/g;

export class Coordinator {
  private running = 0;
  private queue: (() => void)[] = [];
  private d: Deps;
  constructor(d: Deps) { this.d = d; }

  handle(e: MaxEventRow): void {
    if (e.kind !== "user_msg") return;
    void this.run(e).catch((err) => this.d.post({ kind: "error", actor: "coordinator", payload: { forId: e.id, message: String(err?.message ?? err) } }).catch(() => {}));
  }

  private async run(e: MaxEventRow) {
    const text = String(e.payload.text);
    const voice = e.payload.source === "voice";
    const sl = e.payload.source === "slack" ? (e.payload.slack as { channel?: string; msgTs?: string; userName?: string; user?: string } | undefined) : undefined;
    const audit = sl ? { who: `슬랙 ${sl.userName ?? sl.user ?? "?"}`, ref: `slack:${sl.channel}/${sl.msgTs}` } : {};
    const log = (projectId: string | null, result: string) => { if (voice || sl) this.d.ledger?.(ledgerLine({ project: projectId ?? "-", task: text, result, eventId: e.id, ...audit })); };
    await this.d.post({ kind: "ack", actor: "coordinator", payload: { forId: e.id } });
    const projects = this.d.projects();
    const r = await route(text, projects, this.d.llm);
    await this.d.post({ kind: "route", actor: "coordinator", projectId: r.projectId, payload: { forId: e.id, ...r } });
    // Slack approvals happen on the card (owner-only button) before the message ever reaches the relay.
    if (isOutward(text) && e.payload.approved !== true) {
      const answer = "결재가 필요해요. 밖으로 나가는 일이라 바로 실행하지 않았어요. 맥에서 확인한 뒤 진행할게요.";
      await this.d.post({ kind: "agent_msg", actor: "coordinator", projectId: r.projectId, payload: { forId: e.id, text: answer, approval: { action: text, status: "pending", options: ["승인", "취소"] } } });
      return log(r.projectId, "결재 대기");
    }
    const project = projects.find((p) => p.id === r.projectId);
    if (project && /어디까지|진행|상태/.test(text)) {
      const ctx = statusContext(project.id, this.d.history(), ledgerLinesFor(project, this.d.ledgerText()));
      const answer = await this.d.llm(ctx.prompt, "sonnet");
      await this.d.post({ kind: "agent_msg", actor: "coordinator", projectId: project.id, payload: { forId: e.id, text: answer }, refs: ctx.refs.slice(0, 20) });
      return log(project.id, answer);
    }
    const repo = r.projectId ? this.d.repoOf(r.projectId) : null;
    if (r.mode === "work" && repo) return this.work(e, text, r.projectId!, repo, voice || sl ? log : null, voice);
    const answer = await this.d.llm(text, "sonnet");
    await this.d.post({ kind: "agent_msg", actor: "coordinator", projectId: r.projectId, payload: { forId: e.id, text: answer } });
    log(r.projectId, answer);
    for (const m of answer.matchAll(ARTIFACT)) await this.d.post({ kind: "artifact", actor: "coordinator", projectId: r.projectId, payload: { path: m[1] } });
  }

  private async work(e: MaxEventRow, text: string, projectId: string, repo: string, log: ((p: string, result: string) => void) | null, notify = false) {
    if (this.running >= (this.d.maxWorkers ?? 4)) await new Promise<void>((r) => this.queue.push(r));
    this.running++;
    const workerId = randomUUID().slice(0, 8);
    try {
      await this.d.post({ kind: "worker_started", actor: `worker:${workerId}`, projectId, payload: { forId: e.id, workerId, model: "sonnet" } });
      let last = 0;
      // step posts are fire-and-forget but chained, so they land in order and before worker_done
      let chain: Promise<unknown> = Promise.resolve();
      const onStep = (s: Step) => {
        const now = Date.now();
        if (s.kind !== "result" && now - last < 2000) return;
        last = now;
        chain = chain.then(() => this.d.post({ kind: "worker_step", actor: `worker:${workerId}`, projectId, payload: { workerId, step: s } })).catch(() => {});
      };
      const { files, ...res } = await this.d.engine.start({ id: workerId, repo, prompt: text, model: "sonnet" }, onStep);
      await chain;
      await this.d.post({ kind: "worker_done", actor: `worker:${workerId}`, projectId, payload: { workerId, ...res } });
      if (log) {
        const result = `${res.ok ? "완료" : "실패"}: ${res.text}`;
        log(projectId, result);
        if (notify) await this.d.notify?.(`Arca Max ${projectId}: ${text.slice(0, 80)}\n→ ${result.slice(0, 300)}`).catch(() => {});
      }
      for (const f of files ?? []) await this.d.post({ kind: "artifact", actor: `worker:${workerId}`, projectId, payload: { workerId, ...f } }).catch(() => {});
      for (const m of res.text.matchAll(ARTIFACT)) await this.d.post({ kind: "artifact", actor: `worker:${workerId}`, projectId, payload: { workerId, path: m[1] } });
    } finally {
      this.running--;
      this.queue.shift()?.();
    }
  }
}
