import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { Relay } from "./relay.ts";
import { scopedCursor } from "./cursor.ts";
import { runPairedRelay } from "./session.ts";

const CFG = join(homedir(), ".arca-max");
mkdirSync(CFG, { recursive: true, mode: 0o700 });
const keychain = (account: string) => execFileSync("/usr/bin/security", ["find-generic-password", "-s", "arca-max", "-a", account, "-w"]).toString().trim();
const token = keychain("runner");
const proof = keychain("runner-proof");
const base = process.env.ARCA_MAX_RELAY ?? "https://arca-the-zone-bio.vercel.app";
await runPairedRelay(new Relay(base, token, proof), (scope) => scopedCursor(CFG, base, scope));
