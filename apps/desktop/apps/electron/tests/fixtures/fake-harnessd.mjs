#!/usr/bin/env node
// A stand-in for arca-harnessd in the shell tests: it reads --config like the
// daemon, binds the configured loopback tcp endpoint, and stays alive until
// signalled. `ignoreSigterm: true` in the config skips the SIGTERM default so
// tests can exercise the SIGKILL escalation. No real accounts, keys, or
// endpoints are involved.

import { readFileSync } from "node:fs";
import { createServer } from "node:http";

const configIndex = process.argv.indexOf("--config");
const configPath = configIndex === -1 ? null : process.argv[configIndex + 1];
if (!configPath) {
  console.error("usage: fake-harnessd --config <path>");
  process.exit(1);
}

const config = JSON.parse(readFileSync(configPath, "utf8"));

if (config.ignoreSigterm) process.on("SIGTERM", () => {});

const listen = config.tcp?.listen ?? "127.0.0.1:4733";
const match = /^(?:\[([^\]]+)\]|([^:]+)):(\d+)$/.exec(listen) ?? [];
const host = (match[1] ?? match[2]) ?? "127.0.0.1";
const port = Number(match[3] ?? 4733);
const server = createServer((request, response) => {
  response.writeHead(200, { "content-type": "application/json" });
  response.end(JSON.stringify({ ok: true, path: request.url }));
});
server.on("error", (error) => {
  console.error(String(error));
  process.exit(1);
});
server.listen(port, host, () => {
  console.log(`fake-harnessd listening on ${listen}`);
});
