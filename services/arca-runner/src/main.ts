import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { Relay, follow } from "./relay.ts";
import { Coordinator } from "./coordinator.ts";
import { consume, loadBacklog, scopedCursor } from "./cursor.ts";
import { statusEvent, type StatusEvent } from "./status.ts";
import type { MaxEventRow } from "./types.ts";

const CFG = join(homedir(), ".arca-max");
const MAX_STATUS_HISTORY = 2000;
mkdirSync(CFG, { recursive: true, mode: 0o700 });
// Use the already paired device token. No local project or user files enter the relay.
const token = execFileSync("/usr/bin/security", ["find-generic-password", "-s", "arca-max", "-a", "runner", "-w"]).toString().trim();
const base = process.env.ARCA_MAX_RELAY ?? "https://arca-the-zone-bio.vercel.app";
const relay = new Relay(base, token);
const cursor = scopedCursor(CFG, base, token);
const history: StatusEvent[] = [];
const remember = (event: MaxEventRow) => {
  const status = statusEvent(event);
  if (!status) return;
  history.push(status);
  if (history.length > MAX_STATUS_HISTORY) history.shift();
};
const after = await loadBacklog((id, wait) => relay.poll(id, wait), cursor, remember);
const coordinator = new Coordinator({ post: (e) => relay.post(e), history: () => history });
const heartbeat = () => relay.heartbeat(["mac"]).catch((error: Error) => console.error(error.message));
void heartbeat();
const timer = setInterval(() => void heartbeat(), 20_000);
try {
  await consume(follow(relay, after), cursor, (e) => coordinator.handle(e), remember);
} finally {
  clearInterval(timer);
}
