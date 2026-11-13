import { execFileSync, spawn } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { Relay, follow } from "./relay.ts";
import { claudeLlm } from "./llm.ts";
import { DirectEngine } from "./engine.ts";
import { Coordinator } from "./coordinator.ts";
import { appendPending } from "./ledger.ts";
import type { Project } from "./router.ts";
import type { MaxEventRow } from "./types.ts";

const CFG = join(homedir(), ".arca-max");
mkdirSync(CFG, { recursive: true });
// Device token lives in the login keychain (spec N3); `security add-generic-password -s arca-max -a runner -w <token>` once at pairing.
const token = execFileSync("security", ["find-generic-password", "-s", "arca-max", "-a", "runner", "-w"]).toString().trim();
const base = process.env.ARCA_MAX_RELAY ?? "https://arca-the-zone-bio.vercel.app";
const relay = new Relay(base, token);
const load = <T>(f: string, dflt: T): T => (existsSync(join(CFG, f)) ? JSON.parse(readFileSync(join(CFG, f), "utf8")) : dflt);
// projects.json: [{id,name,aliases,summary,repo}] — seeded by hand in M1, by onboarding import in M4.
const projects = () => load<(Project & { repo?: string })[]>("projects.json", []);
const ledgerPath = process.env.ARCA_MAX_LEDGER ?? join(homedir(), "orca/projects/CORE/ledger");
const history: MaxEventRow[] = [];
// Voice tasks: one line in the ARCA ledger outbox (synced into the CORE ledger), completion via the Arca Telegram bot (no APNs yet).
const outbox = process.env.ARCA_MAX_OUTBOX ?? join(homedir(), "Documents/ME/arca/ledger-outbox.md");
const reportMin = process.env.ARCA_MAX_NOTIFY_CMD ?? join(homedir(), "orca/projects/CORE/bin/report-min");
const notify = (text: string) => new Promise<void>((resolve) => {
  const p = spawn(reportMin, [], { stdio: ["pipe", "inherit", "inherit"] });
  p.on("error", (err) => { console.error("notify failed", err.message); resolve(); });
  p.on("close", (code) => { if (code) console.error("notify exit", code); resolve(); });
  p.stdin.end(text);
});

const coord = new Coordinator({
  post: (e) => relay.post(e),
  llm: claudeLlm,
  engine: new DirectEngine(),
  projects,
  repoOf: (id) => projects().find((p) => p.id === id)?.repo ?? null,
  history: () => history,
  ledger: (line) => { try { appendPending(outbox, line); } catch (err) { console.error("ledger failed", (err as Error).message); } },
  notify,
  ledgerText: () => { try { return execFileSync("sh", ["-c", `cat "${ledgerPath}"/*.md`]).toString(); } catch { return ""; } },
});

const has = (cmd: string) => { try { execFileSync("which", [cmd]); return true; } catch { return false; } };
const caps = ["mac", ...(existsSync("/Applications/Xcode.app") ? ["xcode"] : []), ...(has("aside") ? ["aside"] : [])];
setInterval(() => void relay.heartbeat(caps).catch(() => {}), 20_000);
void relay.heartbeat(caps).catch(() => {});

// First run starts from "now" so old messages are not re-executed; afterwards cursor.json is the last handled id.
const cursorFile = join(CFG, "cursor.json");
const saveCursor = (after: number) => writeFileSync(cursorFile, JSON.stringify({ after }));
if (!existsSync(cursorFile)) saveCursor((await relay.poll(0, 0)).reduce((m, e) => Math.max(m, e.id), 0));
let cursor = Number(load<{ after: number }>("cursor.json", { after: 0 }).after);

for await (const e of follow(relay, 0)) {
  history.push(e); if (history.length > 2000) history.shift();
  if (e.kind === "user_msg" && e.id > cursor) { coord.handle(e); cursor = e.id; saveCursor(cursor); }
}
