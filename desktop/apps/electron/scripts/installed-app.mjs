#!/usr/bin/env node
// Drives the installed Arca app for real-app checks without taking focus from the person at the Mac.
// `start` relaunches the app in the background (`open -g`) with a loopback DevTools port; the other
// commands talk to its window over the Chrome DevTools Protocol, so no click, key or screenshot
// brings Arca forward. `stop` quits it and relaunches it in the background without the port.
//
//   node scripts/installed-app.mjs start [--app ~/Applications/Arca.app] [--port 9333]
//   node scripts/installed-app.mjs eval '<expression>'      prints the JSON result
//   node scripts/installed-app.mjs click '<css selector>'   presses the element's centre
//   node scripts/installed-app.mjs type '<text>'            inserts text at the focused field
//   node scripts/installed-app.mjs key Enter|Escape|ArrowDown|ArrowUp|Tab|Backspace
//   node scripts/installed-app.mjs shot <file.png>
//   node scripts/installed-app.mjs stop
import { execFile } from "node:child_process";
import { Buffer } from "node:buffer";
import { writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { promisify } from "node:util";

const run = promisify(execFile);
const BUNDLE = "com.thezone.arca.desktop.electron";
const args = process.argv.slice(2);
const option = (name, fallback) => { const i = args.indexOf(`--${name}`); return i >= 0 ? args.splice(i, 2)[1] : fallback; };
const appPath = option("app", `${homedir()}/Applications/Arca.app`);
const port = Number(option("port", "9333"));
const [command, ...rest] = args;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function running() {
  const { stdout } = await run("/usr/bin/pgrep", ["-f", `${appPath}/Contents/MacOS/`]).catch(() => ({ stdout: "" }));
  return stdout.trim().length > 0;
}

async function quit() {
  // Quitting through Apple Events does not bring the app forward.
  await run("/usr/bin/osascript", ["-e", `tell application id "${BUNDLE}" to quit`]).catch(() => {});
  for (let i = 0; i < 60 && await running(); i++) await sleep(500);
  if (await running()) throw new Error("Arca did not quit");
}

async function launch(extra) {
  await run("/usr/bin/open", ["-g", "-a", appPath, ...(extra.length ? ["--args", ...extra] : [])]);
}

async function page() {
  for (let i = 0; i < 120; i++) {
    const list = await fetch(`http://127.0.0.1:${port}/json/list`).then((r) => r.json()).catch(() => null);
    const target = list?.find((t) => t.type === "page" && t.url.includes("/renderer/index.html"));
    if (target) return target.webSocketDebuggerUrl;
    await sleep(500);
  }
  throw new Error(`no Arca window on DevTools port ${port}; run start first`);
}

async function connect() {
  const socket = new WebSocket(await page());
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  let id = 0;
  const waiting = new Map();
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    const pending = waiting.get(message.id);
    if (!pending) return;
    waiting.delete(message.id);
    if (message.error) pending.reject(new Error(message.error.message)); else pending.resolve(message.result);
  };
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    waiting.set(++id, { resolve, reject });
    socket.send(JSON.stringify({ id, method, params }));
  });
  // The page behaves as focused (focus, blur, :focus) while the window stays in the background.
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  return { send, close: () => socket.close() };
}

async function evaluate(cdp, expression) {
  const { result, exceptionDetails } = await cdp.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}

const KEYS = {
  Enter: { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" },
  Escape: { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 },
  Tab: { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 },
  Backspace: { key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 },
  ArrowDown: { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 },
  ArrowUp: { key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38 },
};

async function main() {
  if (command === "start") {
    await quit();
    await launch([`--remote-debugging-port=${port}`, "--remote-allow-origins=http://127.0.0.1",
      // A window behind other apps keeps painting, so screenshots stay current.
      "--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding", "--disable-background-timer-throttling"]);
    await page();
    console.log(`Arca is running in the background with DevTools on 127.0.0.1:${port}`);
    return;
  }
  if (command === "stop") {
    await quit();
    await launch([]);
    console.log("Arca relaunched in the background without a DevTools port");
    return;
  }
  const cdp = await connect();
  try {
    if (command === "eval") console.log(JSON.stringify(await evaluate(cdp, rest[0]), null, 2));
    else if (command === "click") {
      const box = await evaluate(cdp, `(() => { const el = document.querySelector(${JSON.stringify(rest[0])}); if (!el) return null;
        el.scrollIntoView({ block: "nearest" }); const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
      if (!box) throw new Error(`nothing matches ${rest[0]}`);
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
        await cdp.send("Input.dispatchMouseEvent", { type, x: box.x, y: box.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
      }
    } else if (command === "type") await cdp.send("Input.insertText", { text: rest[0] });
    else if (command === "key") {
      const key = KEYS[rest[0]];
      if (!key) throw new Error(`unknown key ${rest[0]}`);
      await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", ...key });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...key, text: undefined });
    } else if (command === "shot") {
      const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
      writeFileSync(rest[0], Buffer.from(data, "base64"));
      console.log(rest[0]);
    } else throw new Error("usage: installed-app.mjs start|eval|click|type|key|shot|stop");
  } finally {
    cdp.close();
  }
}

main().catch((error) => { console.error(error.message); process.exit(1); });
