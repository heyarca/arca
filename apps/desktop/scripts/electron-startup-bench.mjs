// Adapted from heyarca/t3-poc scripts/arca-startup-bench.mjs. times a packaged app from spawn to first paint, the first on-top control of the first screen, and the
// desktop's "backend ready". Cold runs drop the file cache (`sudo -n purge`) and compile cache.
// node scripts/arca-startup-bench.mjs --app X.app --runs 7 --mode cold|warm 
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeUtil from "node:util";

const { values } = NodeUtil.parseArgs({
  options: {
    app: { type: "string" },
    runs: { type: "string", default: "7" },
    mode: { type: "string", default: "warm" },
    out: { type: "string" },
    proof: { type: "string" },
    theme: { type: "string" },
  },
});
const appPath = values.app;
if (!appPath) throw new Error("--app is required");
const macOS = NodePath.join(appPath, "Contents/MacOS");
const executable = NodePath.join(macOS, NodeFS.readdirSync(macOS)[0]);
// A short path keeps the daemon's Unix socket within macOS's length limit.
const home = NodeFS.mkdtempSync("/private/tmp/arca-startup-bench-");
const t3 = createServer();
const sockets = new Set();
t3.on("upgrade", (request, socket) => {
  const key = request.headers["sec-websocket-key"];
  if (!key) { socket.destroy(); return; }
  const accept = createHash("sha1").update(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest("base64");
  const upgrade = () => socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
  if (values.proof) {
    const timer = setTimeout(upgrade, 3000);
    socket.once("close", () => clearTimeout(timer));
  } else upgrade();
  sockets.add(socket);
  socket.on("close", () => sockets.delete(socket));
  socket.on("error", () => socket.destroy());
  socket.resume();
});
await new Promise((resolve, reject) => {
  t3.once("error", reject);
  t3.listen(0, "127.0.0.1", resolve);
});
const config = NodePath.join(home, "daemon.json");
const secret = NodePath.join(home, "secret");
const net = await import("node:net");
const listener = net.createServer();
await new Promise((resolve, reject) => {
  listener.once("error", reject);
  listener.listen(0, "127.0.0.1", resolve);
});
const { port: daemonPort } = listener.address();
await new Promise((resolve) => listener.close(resolve));
NodeFS.writeFileSync(secret, "benchmark-only-caller-secret-00000000", { mode: 0o600 });
NodeFS.writeFileSync(config, JSON.stringify({
  databasePath: NodePath.join(home, "daemon.db"),
  socketPath: NodePath.join(home, "daemon.sock"),
  issuer: "https://example.invalid",
  userId: "startup-benchmark",
  tcp: { listen: `127.0.0.1:${daemonPort}` },
  auth: { callerSecretFile: secret },
  t3: {
    url: `ws://127.0.0.1:${t3.address().port}`,
    auth: { type: "bearer", secretFile: secret },
    backendInstance: "startup-benchmark",
    stateDir: NodePath.join(home, "t3"),
  },
  projects: [],
}));
const TIMEOUT = 60_000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function cdp(wsUrl) {
  const ws = new WebSocket(wsUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = rej;
  });
  let id = 0;
  let onException;
  const pending = new Map();
  ws.onmessage = (event) => {
    const msg = JSON.parse(event.data);
    if (msg.method === "Runtime.exceptionThrown") onException?.();
    if (msg.id && pending.has(msg.id)) {
      pending.get(msg.id)(msg);
      pending.delete(msg.id);
    }
  };
  return {
    watchExceptions: (listener) => { onException = listener; },
    send: (method, params = {}) =>
      new Promise((res) => {
        const msgId = ++id;
        pending.set(msgId, res);
        // A page that reloads or closes never answers; report it as no result.
        setTimeout(() => pending.delete(msgId) && res({}), 1000);
        try {
          ws.send(JSON.stringify({ id: msgId, method, params }));
        } catch {
          res({});
        }
      }),
    close: () => ws.close(),
  };
}

// Runs in the page. Returns epoch ms for paint and for the first enabled control of the first screen, or null.
const PROBE = `(() => {
  const fcp = performance.getEntriesByName("first-contentful-paint")[0];
  const w = window.__arcaBench ??= {};
  if (w.interactive == null) {
    // The first enabled control beside the sidebar that is on top (not covered by the boot frame or an overlay).
    const el = [...document.querySelectorAll("#root .workspace button, #root .workspace textarea")].find((e) => {
      if (e.disabled) return false;
      const r = e.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return false;
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return hit !== null && (hit === e || e.contains(hit));
    });
    if (el) {
      w.interactive = performance.timeOrigin + performance.now();
      const scripts = performance.getEntriesByType("resource").filter((e) => /[.]m?js([?]|$)/.test(e.name));
      w.js = { files: scripts.length, kb: Math.round(scripts.reduce((n, e) => n + (e.decodedBodySize || 0), 0) / 1024) };
      w.screen = el.closest(".chat-stage") ? "agent" : el.closest(".library-split") ? "notetaker" : "world";
    }
  }
  return JSON.stringify({
    url: location.href,
    screen: w.screen ?? null,
    js: w.js ?? null,
    paint: fcp ? performance.timeOrigin + fcp.startTime : null,
    interactive: w.interactive ?? null,
  });
})()`;

async function runOnce(index, mode) {
  if (mode === "cold") {
    NodeFS.rmSync(NodePath.join(home, "compile-cache"), { recursive: true, force: true });
    NodeChildProcess.execFileSync("sudo", ["-n", "purge"]);
    await sleep(1500);
  }
  const start = Date.now();
  const child = NodeChildProcess.spawn(executable, ["--remote-debugging-port=0", "--arca-startup-bench", `--user-data-dir=${home}/profile`], {
    stdio: ["ignore", "pipe", "pipe"],
    env: {
      ...process.env,
      ARCA_HARNESSD_CONFIG: config,
      NODE_COMPILE_CACHE: NodePath.join(home, "compile-cache"),
    },
  });
  const exited = new Promise((resolve) => child.once("exit", resolve));
  let stdout = "";
  child.stdout.on("data", (chunk) => { stdout += chunk; });
  let page = null;
  let errors = 0;
  const stop = () => child.kill("SIGTERM");
  process.once("SIGINT", stop);
  process.once("SIGTERM", stop);
  try {
    let stderr = "";
    const wsUrl = await new Promise((res, rej) => {
      const timer = setTimeout(() => rej(new Error("no DevTools")), TIMEOUT);
      child.stderr.on("data", (c) => {
        stderr += c;
        const m = /DevTools listening on (ws:\/\/\S+)/.exec(stderr);
        if (m) {
          clearTimeout(timer);
          res(m[1]);
        }
      });
    });
    const port = new URL(wsUrl).port;
    let result = null;
    let pageUrl = null;
    while (Date.now() - start < TIMEOUT) {
      if (!page) {
        if (child.exitCode !== null || child.signalCode !== null) break;
      const targets = await fetch(`http://127.0.0.1:${port}/json/list`).then((r) => r.json()).catch(() => []);
        const t = targets.find((x) => x.type === "page" && !x.url.startsWith("devtools") && x.webSocketDebuggerUrl && !/capture/.test(x.url));
        if (t) {
          page = await cdp(t.webSocketDebuggerUrl).catch(() => null);
          pageUrl = t.url;
          if (page) {
            page.watchExceptions(() => { errors++; });
            await page.send("Runtime.enable");
            if (values.theme) await page.send("Emulation.setEmulatedMedia", {
              features: [{ name: "prefers-color-scheme", value: values.theme }],
            });
          }
        }
      }
      if (page) {
        const r = await page.send("Runtime.evaluate", { expression: PROBE, returnByValue: true });
        if (!r.result) {
          page.close();
          page = null;
        }
        const v = r.result?.result?.value ? JSON.parse(r.result.result.value) : null;
        if (v?.interactive) {
          result = v;
          if (!v.paint && Date.now() - v.interactive < 1000) continue;
          result = v;
          break;
        }
      }
      await sleep(10);
    }
    if (values.proof && index >= 0 && page && result) {
      const capture = async (name) => {
        const shot = await page.send("Page.captureScreenshot", { format: "png" });
        NodeFS.writeFileSync(`${values.proof}-${name}.png`, Buffer.from(shot.result.data, "base64"));
      };
      await capture("first-observed");
      // The composer is on the agent, one click from the first screen.
      const focused = await page.send("Runtime.evaluate", { awaitPromise: true, expression: `(async () => {
        document.querySelectorAll("#root .primary-nav .nav-button")[1].click();
        while (!document.querySelector("#root .composer textarea")) await new Promise(requestAnimationFrame);
        document.querySelector("#root .composer textarea").focus();
      })()` });
      if (focused.result?.exceptionDetails) throw new Error("could not focus the agent's composer");
      await page.send("Input.insertText", { text: "Typing before the daemon is ready" });
      const verify = await page.send("Runtime.evaluate", {
        expression: `document.querySelector("#root .composer textarea")?.value`, returnByValue: true,
      });
      if (verify.result?.result?.value !== "Typing before the daemon is ready" || stdout.includes("[arca-startup] daemon ")) {
        throw new Error("typing was not verified before daemon readiness");
      }
      await capture("agent-before-daemon");
    }
    const phases = {};
    const deadline = Date.now() + 12_000;
    do {
      for (const [, phase, time] of stdout.matchAll(/\[arca-startup\] (\w+) (\d+)/g)) {
        phases[phase] = Number(time) - start;
      }
      if (phases.daemon !== undefined || child.exitCode !== null) break;
      await sleep(20);
    } while (Date.now() < deadline);
    const row = {
      run: index,
      mode,
      paint: result?.paint ? Math.round(result.paint - start) : null,
      interactive: result?.interactive ? Math.round(result.interactive - start) : null,
      ...phases,
      errors,
      daemon: phases.daemon ?? null,
      url: result?.url ?? pageUrl,
      screen: result?.screen ?? null,
      js: result?.js ?? null,
    };
    console.log(JSON.stringify(row));
    return row;
  } finally {
    process.off("SIGINT", stop);
    process.off("SIGTERM", stop);
    page?.close();
    if (child.exitCode === null && child.signalCode === null) {
      // The benchmark signal invokes the normal Electron quit path.
      child.kill("SIGTERM");
      const timer = setTimeout(() => child.kill("SIGKILL"), 10_000);
      await exited;
      clearTimeout(timer);
    }
    await sleep(1000);
  }
}

const median = (xs) => {
  const s = xs.filter((x) => x !== null).sort((a, b) => a - b);
  return s.length ? s[Math.floor((s.length - 1) / 2)] : null;
};
const runs = Number(values.runs);
// One unmeasured launch seeds the home (migrations, first-run setup).
try {
  await runOnce(-1, "warm");
  const rows = [];
  for (let i = 0; i < runs; i++) rows.push(await runOnce(i, values.mode));
  const summary = {};
  for (const key of ["main", "ready", "window", "paint", "interactive", "sidecar", "daemon"]) {
    const xs = rows.map((r) => r[key] ?? null).filter((x) => x !== null);
    summary[key] = { p50: median(xs), min: Math.min(...xs), max: Math.max(...xs), raw: rows.map((r) => r[key] ?? null) };
  }
  const report = { app: appPath, mode: values.mode, runs, summary, rows };
  console.log(JSON.stringify(report, null, 2));
  if (values.out) NodeFS.writeFileSync(values.out, JSON.stringify(report, null, 2));
} finally {
  for (const socket of sockets) socket.destroy();
  t3.close();
  NodeFS.rmSync(home, { recursive: true, force: true });
}
