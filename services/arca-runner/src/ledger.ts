import { existsSync, readFileSync, writeFileSync } from "node:fs";

const flat = (s: string, n: number) => { const t = s.replace(/\s+/g, " ").replace(/\|/g, "/").trim(); return t.length > n ? t.slice(0, n) + "…" : t; };
const kst = (d: Date) => new Intl.DateTimeFormat("sv-SE", { timeZone: "Asia/Seoul", dateStyle: "short", timeStyle: "short" }).format(d);

/** One CORE-ledger-outbox line: `- YYYY-MM-DD HH:MM | Arca Max[(who)] | <project> | 실행 | <task> → <result> | event:<id>[ ref]` (KST). */
export function ledgerLine(x: { at?: Date; project: string; task: string; result: string; eventId: number; who?: string; ref?: string }): string {
  const actor = x.who ? `Arca Max(${flat(x.who, 40)})` : "Arca Max";
  return `- ${kst(x.at ?? new Date())} | ${actor} | ${flat(x.project, 40)} | 실행 | ${flat(x.task, 80)} → ${flat(x.result, 120)} | event:${x.eventId}${x.ref ? ` ${flat(x.ref, 80)}` : ""}`;
}

/** Inserts `line` right under `## pending` (newest first, like the other writers). Creates the header if missing. */
export function appendPending(file: string, line: string): void {
  const text = existsSync(file) ? readFileSync(file, "utf8") : "";
  const i = text.indexOf("## pending\n");
  const out = i >= 0 ? text.slice(0, i + 11) + line + "\n" + text.slice(i + 11)
    : (text ? text.replace(/\n*$/, "\n\n") : "") + "## pending\n" + line + "\n";
  writeFileSync(file, out);
}
