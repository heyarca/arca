#!/usr/bin/env node
// A stand-in for the arca-notch helper: it records what it was given (argv, whether the
// bearer leaked into its environment, every stdin line) to the file named by its first
// stdin config's `art` folder, answers with the clicks a test asks for, and exits when
// stdin closes, like the real helper.
import { appendFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";

let log = null;
createInterface({ input: process.stdin }).on("line", (line) => {
  const message = JSON.parse(line);
  if (message.type === "config") {
    log = join(message.art, "seen.jsonl");
    const leaked = Object.values(process.env).some((value) => value === message.bearer) || process.argv.includes(message.bearer);
    appendFileSync(log, JSON.stringify({ argv: process.argv.slice(2), leaked }) + "\n");
    // Valid clicks, then ones the shell must drop.
    process.stdout.write('{"type":"ready"}\n');
    process.stdout.write('{"type":"open-thread","id":"' + "a".repeat(64) + '"}\n');
    process.stdout.write('{"type":"open-thread","id":"../etc"}\n');
    process.stdout.write('{"type":"attach","paths":["relative.png"]}\n');
    process.stdout.write("not json\n");
    process.stdout.write('{"type":"toggle-window"}\n');
    process.stdout.write('{"type":"record","action":"start"}\n');
    process.stdout.write('{"type":"start-talk"}\n');
  }
  if (log) appendFileSync(log, line + "\n");
});
process.stdin.on("end", () => process.exit(0));
