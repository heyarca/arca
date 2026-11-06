import { randomUUID } from "node:crypto";
import type { Llm } from "./llm.ts";
import type { WorkerEngine } from "./engine.ts";
import type { Step } from "./stream.ts";
import { route, type Project } from "./router.ts";
import { statusContext, ledgerLinesFor } from "./status.ts";
import type { MaxEventInput, MaxEventRow } from "./types.ts";

type Deps = { post: (e: MaxEventInput) => Promise<unknown>; llm: Llm; engine: WorkerEngine; projects: () => Project[]; repoOf: (id: string) => string | null; history: () => MaxEventRow[]; ledgerText: () => string; maxWorkers?: number };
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
    await this.d.post({ kind: "ack", actor: "coordinator", payload: { forId: e.id } });
    const projects = this.d.projects();
    const r = await route(text, projects, this.d.llm);
    await this.d.post({ kind: "route", actor: "coordinator", projectId: r.projectId, payload: { forId: e.id, ...r } });
    const project = projects.find((p) => p.id === r.projectId);
    if (project && /어디까지|진행|상태/.test(text)) {
      const ctx = statusContext(project.id, this.d.history(), ledgerLinesFor(project, this.d.ledgerText()));
      const answer = await this.d.llm(ctx.prompt, "sonnet");
      await this.d.post({ kind: "agent_msg", actor: "coordinator", projectId: project.id, payload: { forId: e.id, text: answer }, refs: ctx.refs.slice(0, 20) });
      return;
    }
    const repo = r.projectId ? this.d.repoOf(r.projectId) : null;
    if (r.mode === "work" && repo) return this.work(e, text, r.projectId!, repo);
    const answer = await this.d.llm(text, "sonnet");
    await this.d.post({ kind: "agent_msg", actor: "coordinator", projectId: r.projectId, payload: { forId: e.id, text: answer } });
    for (const m of answer.matchAll(ARTIFACT)) await this.d.post({ kind: "artifact", actor: "coordinator", projectId: r.projectId, payload: { path: m[1] } });
  }

  private async work(e: MaxEventRow, text: string, projectId: string, repo: string) {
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
      const res = await this.d.engine.start({ id: workerId, repo, prompt: text, model: "sonnet" }, onStep);
      await chain;
      await this.d.post({ kind: "worker_done", actor: `worker:${workerId}`, projectId, payload: { workerId, ...res } });
      for (const m of res.text.matchAll(ARTIFACT)) await this.d.post({ kind: "artifact", actor: `worker:${workerId}`, projectId, payload: { workerId, path: m[1] } });
    } finally {
      this.running--;
      this.queue.shift()?.();
    }
  }
}
