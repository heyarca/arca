// macOS arm64, Node 26+. Run in a GUI login session with a packaged Arca.app.
// node scripts/desktop-perf.mjs /path/to/Arca.app > measurements.jsonl
// By default, run three cold/warm pairs without a system-wide page-cache purge.
// Add the pinned codexMultiAgentWire.json path to measure a real engine turn on each cold launch.
import { execFileSync, spawn } from "node:child_process";
import { copyFile, mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { createInterface } from "node:readline";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { once } from "node:events";
import { performance } from "node:perf_hooks";

if (!process.argv[2]) throw new Error("Pass a packaged Arca.app");
const binary = resolve(process.argv[2], "Contents/MacOS/Arca");
// A pinned upstream protocol fixture enables three cold runs through the real chat stack.
const turnFixture = process.argv[3];
const idleStop = process.argv[4] === "--idle-stop";
if (idleStop && !turnFixture) throw new Error("Idle stop measurement requires the provider fixture");
const epoch = () => performance.timeOrigin + performance.now();

function debuggerPipe(child) {
  const pending = new Map();
  let id = 0, buffer = "";
  child.stdio[4].setEncoding("utf8").on("data", chunk => {
    buffer += chunk;
    let end;
    while ((end = buffer.indexOf("\0")) >= 0) {
      const message = JSON.parse(buffer.slice(0, end));
      buffer = buffer.slice(end + 1);
      pending.get(message.id)?.(message);
    }
  });
  return async (method, params = {}, sessionId) => {
    const key = ++id;
    let timer;
    try {
      return await new Promise((ok, fail) => {
        timer = setTimeout(() => fail(new Error("Timeout: " + method)), 20000);
        pending.set(key, msg => msg.error ? fail(new Error(method + " failed")) : ok(msg.result));
        child.stdio[3].write(JSON.stringify({ id: key, method, params, sessionId }) + "\0");
      });
    } finally { clearTimeout(timer); pending.delete(key); }
  };
}

async function until(read, label, timeout = 45000) {
  const start = performance.now();
  while (performance.now() - start < timeout) {
    const result = await read();
    if (result) return result;
    await sleep(12);
  }
  throw new Error("Timeout: " + label);
}

function processTree(root) {
  // comm contains the executable path only. Do not inspect argv or environment.
  const output = execFileSync("ps", ["-axo", "pid=,ppid=,time=,rss=,comm="], { encoding: "utf8" });
  const all = output.split("\n").flatMap(line => {
    const m = /^\s*(\d+)\s+(\d+)\s+([\d:.]+)\s+(\d+)\s+(.+)$/.exec(line);
    if (!m) return [];
    return [{ pid: +m[1], parent: +m[2], cpu: m[3].split(":").reduce((a, n) => a * 60 + Number(n), 0),
      rssKiB: +m[4], name: basename(m[5]) }];
  });
  const tree = new Set([root]);
  for (let n = 0; n !== tree.size;) {
    n = tree.size;
    for (const proc of all) if (tree.has(proc.parent)) tree.add(proc.pid);
  }
  return all.filter(p => tree.has(p.pid));
}

async function idle(root) {
  const start = performance.now();
  const first = processTree(root);
  const initial = new Map(first.map(p => [p.pid, p.cpu]));
  const seen = new Map();
  let last;
  do {
    await sleep(Math.min(2000, Math.max(0, start + 60000 - performance.now())));
    last = processTree(root);
    for (const p of last) seen.set(p.pid, p);
  } while (performance.now() - start < 60000);
  const elapsed = (performance.now() - start) / 1000;
  const cpuPct = [...seen.values()].reduce((sum, p) => sum + p.cpu - (initial.get(p.pid) ?? 0), 0) / elapsed * 100;
  if (!last.some(p => p.name === "t3") || !last.some(p => p.name === "arca-harnessd")) throw new Error("Incomplete idle process tree");
  return { cpuPct, rssMiB: last.reduce((sum, p) => sum + p.rssKiB, 0) / 1024, elapsed,
    processes: last.map(({ name, pid, rssKiB }) => ({ name, pid, rssMiB: rssKiB / 1024,
      cpuPct: ((seen.get(pid).cpu - (initial.get(pid) ?? 0)) / elapsed) * 100 })) };
}

// Executed only after the real-engine idle sample, on the next document.
// Intercept fixture conversation traffic before the data client binds fetch.
function fixture() {
  const id = "b".repeat(64), title = "Arca benchmark conversation";
  const messages = Array.from({ length: 300 }, (_, i) => ({
    id: "fixture-" + i, role: i % 2 ? "assistant" : "user",
    markdown: "Message " + i + "\n\n" + "A paragraph with **emphasis**, a list and `inline code`. ".repeat(3) + "\n\n- first\n- second",
    createdAt: new Date(1700000000000 + i * 60000).toISOString(),
  }));
  const thread = { id, title, createdAt: messages[0].createdAt, updatedAt: messages.at(-1).createdAt, status: "completed" };
  const actual = window.fetch.bind(window);
  window.fetch = (input, init) => {
    const path = new URL(input instanceof Request ? input.url : input, location.href).pathname;
    if (path.endsWith("/v3/chat/threads") && (init?.method ?? "GET") === "GET") return Promise.resolve(Response.json([{ ...thread, messages: [] }]));
    if (path.endsWith("/v3/chat/threads/" + id)) return Promise.resolve(Response.json({ ...thread, messages }));
    if (path.endsWith("/v3/chat/threads/" + id + "/messages") && init?.method === "POST") {
      const reply = { ...messages.at(-1), id: "fixture-finish", markdown: "" };
      return Promise.resolve(new Response(new ReadableStream({ async start(controller) {
        const enc = new TextEncoder();
        for (let i = 1; i <= 48; i++) {
          await new Promise(resolve => setTimeout(resolve, 20));
          reply.markdown += " token" + i;
          controller.enqueue(enc.encode("event: " + (i === 48 ? "done" : "reply") + "\ndata: " + JSON.stringify(reply) + "\n\n"));
        }
        messages.push({ ...messages[0], id: "fixture-prompt", markdown: "benchmark stream" }, reply);
        controller.close();
      } }), { headers: { "Content-Type": "text/event-stream" } }));
    }
    // No provider command or mutation is allowed during the fixture workload.
    if (init?.method === "POST") return Promise.reject(new Error("Unexpected fixture POST"));
    return actual(input, init);
  };
  localStorage.setItem("arcaAiSetupSeen", "dismissed");
}

async function installFixture(home) {
  const bin = join(home, ".npm-global/bin");
  await mkdir(bin, { recursive: true });
  const peer = await readFile(new URL("./fixtures/perf-codex.mjs", import.meta.url), "utf8");
  await copyFile(turnFixture, join(bin, "wire.json"));
  // Node detects ESM syntax in the extensionless executable.
  await writeFile(join(bin, "codex"), "#!" + process.execPath + "\n" + peer, { mode: 0o755 });
}

async function measureTurn(send, evaluate, pid, prompt = "local memory benchmark") {
  await evaluate('localStorage.setItem("arcaAiSetupSeen", "dismissed")');
  // The app opens on the Notetaker; the composer is on the agent.
  await evaluate('document.querySelector(".composer") || document.querySelectorAll(".primary-nav .nav-button")[1].click()');
  await until(() => evaluate('!!document.querySelector(".composer textarea:not([hidden]):not(:disabled)")'), "agent composer");
  const press = async (key, code, windowsVirtualKeyCode, modifiers = 0) => {
    for (const type of ["keyDown", "keyUp"]) {
      await send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode, modifiers });
    }
  };
  const replyCount = text => evaluate('Array.from(document.querySelectorAll(".thread-messages li")).filter(n => n.textContent.includes(' + JSON.stringify(text) + ')).length');
  const previous = await replyCount("fixture reply");
  const start = performance.now();
  await evaluate('document.querySelector(".composer textarea:not([hidden])").focus()');
  await send("Input.insertText", { text: prompt });
  await press("Enter", "Enter", 13);
  const working = await evaluate('!!document.querySelector(".working-row")');
  await until(async () => (await replyCount("fixture reply")) > previous, "first assistant delta");
  const firstReplyMs = Math.round(performance.now() - start);
  await until(async () => (await replyCount("fixture reply done")) > previous, "completed response");
  await until(() => evaluate('!document.querySelector(".working-row")'), "turn settled");
  if (idleStop) return { firstReplyMs, working };
  await press("j", "KeyJ", 74, 4);
  await until(() => evaluate('!!document.querySelector(".terminal-panel .preview-text")'), "terminal open");
  await evaluate('document.querySelector(".terminal-panel .preview-text").click()');
  await until(() => evaluate('!!document.querySelector(".preview-location")'), "preview open");
  await evaluate('document.querySelector(".preview-toolbar > button:last-child").click()');
  await evaluate('[...document.querySelectorAll(".terminal-head > button")].find(b => ["Close tab", "탭 닫기"].includes(b.getAttribute("aria-label"))).click()');
  await until(() => evaluate('!document.querySelector(".terminal-panel,.dev-preview,webview")'), "panels closed");
  return { firstReplyMs, post: await idle(pid) };
}

async function measure(home, mode, pair) {
  const profile = join(home, "profile");
  if (turnFixture) await installFixture(home);
  const start = epoch();
  const child = spawn(binary, ["--remote-debugging-pipe", "--arca-startup-bench", "--user-data-dir=" + profile], {
    env: { HOME: home, CFFIXED_USER_HOME: home, TMPDIR: home + "/", PATH: "/usr/bin:/bin:/usr/sbin:/sbin", LANG: "en_US.UTF-8" },
    stdio: ["ignore", "pipe", "ignore", "pipe", "pipe"],
  });
  const startupMs = {};
  createInterface({ input: child.stdout }).on("line", line => {
    const mark = /^\[arca-startup\] (main|ready|window) (\d+)$/.exec(line);
    if (mark) startupMs[mark[1]] = Math.round(Number(mark[2]) - start);
  });
  const exit = once(child, "exit");
  const cdp = debuggerPipe(child);
  try {
    const target = await until(async () => (await cdp("Target.getTargets")).targetInfos.find(t =>
      t.type === "page" && t.url.startsWith("file:")), "packaged page");
    const { sessionId } = await cdp("Target.attachToTarget", { targetId: target.targetId, flatten: true });
    const send = (m, args) => cdp(m, args, sessionId);
    const evaluate = async expression => {
      const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (r.exceptionDetails) throw new Error("Page evaluation failed: " + r.exceptionDetails.text);
      return r.result.value;
    };
    const interactive = await until(() => evaluate(`(() => {
      const e = document.querySelector("#root .library-split button:not(:disabled)");
      if (!e || !e.getClientRects().length || document.visibilityState !== "visible") return;
      const r = e.getBoundingClientRect();
      if (document.elementFromPoint(r.x+r.width/2, r.y+r.height/2) !== e) return;
      e.focus(); if (document.activeElement !== e) return;
      return new Promise(ok => requestAnimationFrame(() => ok(performance.timeOrigin + performance.now())));
    })()`), "first Notetaker control focus");
    const engineReady = await evaluate(`(async () => {
      const ep = await window.arca.harnessEndpoint();
      const r = await fetch(ep.chatBaseUrl + "/v3/chat/providers");
      if (!r.ok) {
        const message = (await r.json()).message;
        const known = ["engine I/O failed", "engine exited before readiness", "engine connection failed", "engine authentication unavailable", "invalid provider catalog", "engine rejected the command", "engine startup timed out", "engine refused bootstrap", "incompatible engine response"];
        throw Error("engine catalog HTTP " + r.status + " " + (known.includes(message) ? message : "unclassified"));
      }
      if (!Array.isArray((await r.json()).providers)) throw Error("invalid engine catalog");
      return performance.timeOrigin + performance.now();
    })()`);
    // Dismiss setup for an unlinked user through its normal Escape handler.
    await sleep(turnFixture ? 500 : 4000);
    await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await evaluate('document.activeElement?.blur()');
    if (!turnFixture) await sleep(6000);
    const visible = await evaluate('document.visibilityState === "visible" && !document.querySelector("dialog[open]")');
    if (!visible) throw new Error("The unattended first screen was not visible");
    const row = { pair, mode, startupMs, interactiveMs: Math.round(interactive - start), engineMs: Math.round(engineReady - start) };
    if (idleStop) {
      await measureTurn(send, evaluate, child.pid); // Create the thread before comparing follow-ups.
      const warm = await measureTurn(send, evaluate, child.pid, "reply before idle stop");
      const summarize = processes => ({
        rssMiB: processes.reduce((sum, p) => sum + p.rssKiB, 0) / 1024,
        engineMiB: processes.filter(p => p.name === "t3").reduce((sum, p) => sum + p.rssKiB, 0) / 1024,
      });
      await sleep(5000); // Let the post-turn refresh and local memory work settle.
      const before = processTree(child.pid);
      const engine = before.find(p => p.name === "t3");
      const daemon = before.find(p => p.name === "arca-harnessd");
      if (!engine || !daemon) throw new Error("Missing warm engine or daemon");
      const waitStart = performance.now();
      let after;
      do {
        if (performance.now() - waitStart > 16 * 60_000) throw new Error("Engine stayed resident");
        await sleep(1000);
        after = processTree(child.pid);
      } while (after.some(p => p.pid === engine.pid));
      if (after.some(p => p.name === "t3") || !after.some(p => p.pid === daemon.pid)) {
        throw new Error("The idle stop should leave only the daemon resident");
      }
      const waitMs = Math.round(performance.now() - waitStart);
      const cold = await measureTurn(send, evaluate, child.pid, "reply after idle stop");
      const restarted = processTree(child.pid).find(p => p.name === "t3");
      if (!cold.working || !restarted || restarted.pid === engine.pid) {
        throw new Error("Expected working state and a new engine process");
      }
      row.idleStop = {
        before: summarize(before), after: summarize(after),
        waitMs,
        warmFirstReplyMs: warm.firstReplyMs, restartedFirstReplyMs: cold.firstReplyMs,
        extraFirstReplyMs: cold.firstReplyMs - warm.firstReplyMs, working: cold.working,
      };
    } else if (turnFixture) {
      row.idle = await idle(child.pid);
      Object.assign(row, await measureTurn(send, evaluate, child.pid));
    } else if (mode === "warm") {
      row.idle = await idle(child.pid);
      await send("Page.enable");
      await send("Page.addScriptToEvaluateOnNewDocument", { source: "(" + fixture.toString() + ")()" });
      await send("Page.reload");
      await until(() => evaluate('!!document.querySelector(".thread-row[aria-label=\'Arca benchmark conversation\']")'), "fixture thread");
      await evaluate('document.querySelector(".thread-row[aria-label=\'Arca benchmark conversation\']").click()');
      await until(() => evaluate('document.querySelectorAll(".thread-messages > li").length === 300'), "300 rendered rows");
      await send("Performance.enable");
      const metrics = async () => Object.fromEntries((await send("Performance.getMetrics")).metrics.map(m => [m.name, m.value]));
      const cost = async action => {
        const a = await metrics(); await action(); const b = await metrics();
        return Object.fromEntries(["ScriptDuration", "LayoutDuration", "RecalcStyleDuration", "TaskDuration"].map(k => [k + "Ms", (b[k] - a[k]) * 1000]));
      };
      row.scroll = await cost(() => evaluate(`(async () => {
        const el = document.querySelector(".thread"); const max = el.scrollHeight - el.clientHeight;
        if (max < 1000) throw Error("unscrollable");
        for (let i=0;i<=120;i++) { el.scrollTop = max*i/120; await new Promise(requestAnimationFrame); }
        if (Math.abs(el.scrollTop-max)>2) throw Error("scroll incomplete");
      })()`));
      row.stream = await cost(async () => {
        await evaluate('document.querySelector(".composer textarea:not([hidden])").focus()');
        await send("Input.insertText", { text: "benchmark stream" });
        await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        await send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        await until(() => evaluate('document.querySelector("[data-message-id=fixture-finish]")?.textContent.includes("token48") && document.querySelectorAll(".thread-messages > li").length === 302'), "full rendered stream");
      });
      row.rendererMiB = processTree(child.pid).filter(p => p.name.includes("(Renderer)")).reduce((n, p) => n + p.rssKiB / 1024, 0);
      if (!row.rendererMiB) throw new Error("Renderer RSS missing");
    }
    console.log(JSON.stringify(row));
  } finally {
    if (child.exitCode === null && child.signalCode === null) {
      child.kill("SIGTERM");
      const deadline = setTimeout(() => child.kill("SIGKILL"), 10000);
      try { await exit; } finally { clearTimeout(deadline); }
    }
  }
}

for (let i = 1; i <= (idleStop ? 1 : 3); i++) {
  const home = await mkdtemp("/private/tmp/arca-perf-");
  try {
    await mkdir(join(home, "Library"), { recursive: true });
    await measure(home, "cold", i);
    if (!turnFixture) await measure(home, "warm", i);
  } finally { await rm(home, { recursive: true, force: true, maxRetries: 5 }); }
}
