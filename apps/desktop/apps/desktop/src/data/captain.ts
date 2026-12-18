// The main chat as captain: the split card an agent proposes (`arca-split` block), which model each
// part runs on, and the thread map every chat polls. Nothing here starts work; the card does that
// only after the person approves it.
import { parse } from "@arca/markdown/core";
import { useEffect, useState } from "react";
import type { ChatProject, ChatProvider, DesktopData, ThreadMap, ThreadOverlap } from "./contract";
import { pollWhileVisible } from "./visiblePolling";
import { canSelectAutomatically } from "./modelFilter";

export type SplitKind = "routine" | "hard" | "ui";
export type SplitPart = { title: string; task: string; project: string; kind: SplitKind; after: number[] };
export type SplitProposal = { title: string; tasks: SplitPart[] };

const KINDS: readonly SplitKind[] = ["routine", "hard", "ui"];
const text = (value: unknown, max: number) => typeof value === "string" && value.trim() && value.length <= max ? value.trim() : null;

function decode(source: string): SplitProposal | null {
  let value: unknown;
  try { value = JSON.parse(source); } catch { return null; }
  if (!value || typeof value !== "object") return null;
  const raw = value as { title?: unknown; tasks?: unknown };
  const title = text(raw.title, 200);
  if (!title || !Array.isArray(raw.tasks) || raw.tasks.length < 2 || raw.tasks.length > 6) return null;
  const tasks = raw.tasks.map((item: unknown, index): SplitPart | null => {
    if (!item || typeof item !== "object") return null;
    const t = item as Record<string, unknown>;
    const name = text(t.title, 120), task = text(t.task, 8000), project = text(t.project, 200) ?? "";
    const kind = KINDS.includes(t.kind as SplitKind) ? t.kind as SplitKind : "routine";
    const after = Array.isArray(t.after) ? t.after.filter((n): n is number => Number.isInteger(n) && n >= 0 && n < index) : [];
    return name && task ? { title: name, task, project, kind, after: [...new Set(after)] } : null;
  });
  return tasks.every((t) => t !== null) ? { title, tasks: tasks as SplitPart[] } : null;
}

/** A finished reply's trailing `arca-split` block: the markdown before it and the proposal. */
export function readSplit(source: string, settled: boolean): { markdown: string; split?: SplitProposal } | null {
  if (!source.includes("arca-split")) return null;
  const doc = parse(source, { profile: "arca" });
  const tail = doc.blocks.at(-1);
  if (tail?.kind !== "code" || tail.info !== "arca-split") return null;
  const markdown = source.slice(0, tail.sourceUtf16.start).trimEnd();
  if (!settled) return { markdown };
  const split = decode(tail.copyText);
  return split ? { markdown, split } : null;
}

/** The project a part names: by title, else the main chat's own project, else the only one. */
export function projectFor(name: string, projects: readonly ChatProject[], fallback?: string | null): ChatProject | null {
  const usable = projects.filter((p) => !p.archived && p.canWorktree !== false);
  const want = name.trim().toLowerCase();
  return usable.find((p) => p.title.toLowerCase() === want)
    ?? usable.find((p) => want && p.title.toLowerCase().includes(want))
    ?? usable.find((p) => p.id === fallback)
    ?? (usable.length === 1 ? usable[0]! : null);
}

/** Default routing: routine coding on GPT-6.2 Sol, hard work on Opus, UI on Sonnet; the first ready
 *  model of each family the engine reports, else any ready model. */
const WANT: Record<SplitKind, { driver: string; model: RegExp }[]> = {
  routine: [{ driver: "codex", model: /sol/i }, { driver: "codex", model: /gpt/i }, { driver: "claudeAgent", model: /sonnet/i }],
  hard: [{ driver: "claudeAgent", model: /opus/i }, { driver: "codex", model: /astra/i }, { driver: "codex", model: /gpt/i }],
  ui: [{ driver: "claudeAgent", model: /sonnet/i }, { driver: "claudeAgent", model: /opus/i }, { driver: "codex", model: /gpt/i }],
};
export function modelFor(kind: SplitKind, providers: readonly ChatProvider[]): { provider: string; model: string } | null {
  const ready = providers.filter((p) => p.available).map((p) => ({ ...p, models: p.models.filter((m) => canSelectAutomatically(m.name, p.subscription)) })).filter((p) => p.models.length > 0);
  for (const want of WANT[kind]) {
    for (const p of ready.filter((p) => (p.driver ?? p.id) === want.driver)) {
      const m = p.models.find((m) => want.model.test(m.id) || want.model.test(m.name));
      if (m) return { provider: p.id, model: m.id };
    }
  }
  const p = ready[0];
  const m = p?.models.find((m) => m.isDefault) ?? p?.models[0];
  return p && m ? { provider: p.id, model: m.id } : null;
}

/** The overlaps a thread is in, with the other thread's id. */
export function overlapsOf(map: ThreadMap | null | undefined, id: string | null | undefined): (ThreadOverlap & { other: string })[] {
  if (!map || !id) return [];
  return map.overlaps.filter((o) => o.threads.includes(id)).map((o) => ({ ...o, other: o.threads[0] === id ? o.threads[1] : o.threads[0] }));
}

export const MAP_POLL_MS = 3000;
type Shared = { value: ThreadMap | null | undefined; listeners: Set<(v: ThreadMap | null | undefined) => void>; stop?: () => void };
const shared = new Map<DesktopData, Shared>();

/** The thread map, read every 3 s while the window is visible; every caller shares one poll. */
export function useThreadMap(data: DesktopData, enabled = true): ThreadMap | null | undefined {
  const [value, setValue] = useState<ThreadMap | null | undefined>(() => data.threadMap ? shared.get(data)?.value : null);
  useEffect(() => {
    const read = data.threadMap;
    if (!read || !enabled) return;
    let entry = shared.get(data);
    if (!entry) {
      const fresh: Shared = { value: undefined, listeners: new Set() };
      shared.set(data, fresh);
      fresh.stop = pollWhileVisible(() => void read().then((next) => {
        if (JSON.stringify(next) === JSON.stringify(fresh.value)) return;
        fresh.value = next;
        for (const l of fresh.listeners) l(next);
      }, () => {}), MAP_POLL_MS);
      entry = fresh;
    }
    const current = entry;
    current.listeners.add(setValue);
    setValue(current.value);
    return () => {
      current.listeners.delete(setValue);
      if (current.listeners.size === 0) { current.stop?.(); shared.delete(data); }
    };
  }, [data, enabled]);
  return value;
}
