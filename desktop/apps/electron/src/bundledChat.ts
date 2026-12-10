import { readChatSignal, type ChatSignal } from "./chatAlerts";
import { spawn, type ChildProcess } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { mkdir, realpath } from "node:fs/promises";
import { delimiter, join } from "node:path";
import { codexDirectory } from "./codexInstall";
import { searchDirs } from "./providerLogin";
import { createInterface } from "node:readline";

export async function startBundledChat(resources: string, profile: string, owner: { userId: string; organizationId: string; email?: string } | null, onChild: (child: ChildProcess) => void, log: (line: string) => void, notify: (signal: ChatSignal) => void) {
  const scope = createHash("sha256").update(owner ? JSON.stringify([owner.organizationId, owner.userId]) : "local").digest("hex");
  // Resolve the OS-provided app data anchor, not the account-specific children.
  await mkdir(profile, { recursive: true, mode: 0o700 });
  const state = join(await realpath(profile), "chat", scope);
  await mkdir(state, { recursive: true, mode: 0o700 });
  const bearer = randomBytes(32).toString("hex");
  const child = spawn(join(resources, "harnessd", "arca-harnessd"), [
    "--desktop-chat", state, join(resources, "engine", "t3"), owner?.userId ?? "local",
    ...(owner?.email ? [owner.email] : []),
  ], {
    env: { ...process.env, PATH: [...searchDirs(process.env), join(codexDirectory(profile), "bin")].join(delimiter) },
    stdio: ["pipe", "pipe", "pipe"],
  });
  onChild(child);
  const ready = new Promise<number>((resolve, reject) => {
    const timer = setTimeout(() => { child.kill(); reject(new Error("chat daemon startup timed out")); }, 10000);
    child.once("error", () => { clearTimeout(timer); reject(new Error("chat daemon launch failed")); });
    child.once("exit", () => { clearTimeout(timer); reject(new Error("chat daemon stopped")); });
    createInterface({ input: child.stdout }).on("line", (line) => {
      const signal = readChatSignal(line);
      if (signal) { notify(signal); return; }
      const match = /^listening ([0-9]+)$/.exec(line);
      if (match) { clearTimeout(timer); resolve(Number(match[1])); }
    });
  });
  createInterface({ input: child.stderr }).on("line", (line) => log(line));
  child.stdin.on("error", () => {});
  child.stdin.end(bearer);
  return { target: { host: "127.0.0.1", port: await ready }, bearer };
}

export function chatOwner(record: string | null): { userId: string; organizationId: string; email?: string } | null {
  if (!record) return null;
  const parsed: unknown = JSON.parse(record);
  if (!parsed || typeof parsed !== "object" || !("owner" in parsed) || !parsed.owner ||
      typeof parsed.owner !== "object" || !("userId" in parsed.owner) || typeof parsed.owner.userId !== "string" || !parsed.owner.userId ||
      !("organizationId" in parsed.owner) || typeof parsed.owner.organizationId !== "string" || !parsed.owner.organizationId) {
    throw new Error("invalid Arca sign-in identity");
  }
  const email = "email" in parsed.owner && typeof parsed.owner.email === "string" && parsed.owner.email ? { email: parsed.owner.email } : {};
  return { userId: parsed.owner.userId, organizationId: parsed.owner.organizationId, ...email };
}
