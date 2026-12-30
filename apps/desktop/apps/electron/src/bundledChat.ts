import { readChatSignal, type ChatSignal } from "./chatAlerts";
import { spawn, type ChildProcess } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { lstat, mkdir, readFile, readlink, realpath } from "node:fs/promises";
import { homedir } from "node:os";
import { delimiter, join, relative, resolve, dirname } from "node:path";
import { codexDirectory } from "./codexInstall";
import { searchDirs } from "./providerLogin";
import { createInterface } from "node:readline";

/**
 * The folder an account's chat daemon runs in. A December 2026 beta moved it to ~/.arca/u/<n>/state and
 * left a link behind, and the daemon refuses a linked folder. Follow that link only when the target's
 * own marker names this account's folder, so no other link can lead one account to another's data.
 */
export async function accountState(state: string, home = homedir()): Promise<string> {
  const linked = await lstat(state).then(stat => stat.isSymbolicLink(), () => false);
  if (!linked) return state;
  const refused = new Error("the account's chat folder is a link Arca did not make");
  const target = resolve(dirname(state), await readlink(state));
  const users = join(await realpath(home), ".arca", "u");
  if (!/^[0-9]+\/state$/.test(relative(users, target)) || await realpath(target).catch(() => null) !== target) throw refused;
  const marker: unknown = await readFile(join(target, ".moved-from"), "utf8").then(JSON.parse).catch(() => null);
  if (!marker || typeof marker !== "object" || !("from" in marker) || marker.from !== state) throw refused;
  return target;
}

export async function startBundledChat(resources: string, profile: string, owner: { userId: string; organizationId: string } | null, onChild: (child: ChildProcess) => void, log: (line: string) => void, notify: (signal: ChatSignal) => void, recordingChanged: () => void) {
  const scope = createHash("sha256").update(owner ? JSON.stringify([owner.organizationId, owner.userId]) : "local").digest("hex");
  // Resolve the OS-provided app data anchor, not the account-specific children.
  await mkdir(profile, { recursive: true, mode: 0o700 });
  const account = join(await realpath(profile), "chat", scope);
  const state = await accountState(account);
  await mkdir(state, { recursive: true, mode: 0o700 });
  const bearer = randomBytes(32).toString("hex");
  const child = spawn(join(resources, "harnessd", "arca-harnessd"), [
    "--desktop-chat", state, join(resources, "engine", "t3"), owner?.userId ?? "local",
    // Its name is the account's Gmail profile and the speech models are next to it, also after a move.
    account,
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
      if (line === "recording-changed") { recordingChanged(); return; }
      const signal = readChatSignal(line);
      if (signal) { notify(signal); return; }
      const match = /^listening ([0-9]+)$/.exec(line);
      if (match) { clearTimeout(timer); resolve(Number(match[1])); }
    });
  });
  createInterface({ input: child.stderr }).on("line", (line) => log(line));
  child.stdin.on("error", () => {});
  child.stdin.end(bearer);
  return { target: { host: "127.0.0.1", port: await ready }, bearer, state };
}

export function chatOwner(record: string | null): { userId: string; organizationId: string } | null {
  if (!record) return null;
  const parsed: unknown = JSON.parse(record);
  if (!parsed || typeof parsed !== "object" || !("owner" in parsed) || !parsed.owner ||
      typeof parsed.owner !== "object" || !("userId" in parsed.owner) || typeof parsed.owner.userId !== "string" || !parsed.owner.userId ||
      !("organizationId" in parsed.owner) || typeof parsed.owner.organizationId !== "string" || !parsed.owner.organizationId) {
    throw new Error("invalid Arca sign-in identity");
  }
  return { userId: parsed.owner.userId, organizationId: parsed.owner.organizationId };
}
