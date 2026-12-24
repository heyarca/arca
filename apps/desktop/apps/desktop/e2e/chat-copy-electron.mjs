/* global console, getComputedStyle */
// From desktop/, serve `pnpm --filter @arca/desktop exec vite --config e2e/polish-1204.vite.config.ts`.
// Then: pnpm --filter @arca/electron exec electron ../desktop/e2e/chat-copy-electron.mjs [output-dir] [port]
// Copy stays out of sight until the pointer or the keyboard is on a message, and never moves the message or
// Arca's reaction beside it.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { app, BrowserWindow, nativeTheme } from "electron";

const [out, port = "1431"] = process.argv.slice(2);
app.setPath("userData", mkdtempSync(join(tmpdir(), "arca-chat-copy-")));
if (process.platform === "darwin") app.setActivationPolicy("prohibited");

async function check() {
  nativeTheme.themeSource = "dark";
  const win = new BrowserWindow({ show: false, focusable: false, width: 1440, height: 900, useContentSize: true,
    webPreferences: { sandbox: true, partition: "chat-copy", backgroundThrottling: false } });
  const wc = win.webContents;
  const text = "The download button goes to last month’s build. Fix it.";
  const row = `document.querySelector('li[data-role="user"]')`;
  const inRow = fn => wc.executeJavaScript(`(${fn})(${row})`);
  const wait = fn => wc.executeJavaScript(`new Promise((resolve, reject) => {
    const start = performance.now(); function tick() {
      if ((${fn})(${row})) return resolve(true);
      if (performance.now() - start > 10000) return reject(Error(${JSON.stringify(String(fn))}));
      requestAnimationFrame(tick);
    } tick();
  })`);
  const move = (x, y) => wc.debugger.sendCommand("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  const press = async (key, windowsVirtualKeyCode) => {
    const params = { key, code: key, windowsVirtualKeyCode };
    await wc.debugger.sendCommand("Input.dispatchKeyEvent", key === "Enter" ? { ...params, type: "keyDown", text: "\r" } : { ...params, type: "rawKeyDown" });
    await wc.debugger.sendCommand("Input.dispatchKeyEvent", { ...params, type: "keyUp" });
  };
  const states = {};
  const capture = async name => {
    await wc.executeJavaScript("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
    const boxes = await inRow(r => {
      const box = selector => r.querySelector(selector).getBoundingClientRect().toJSON();
      return { bubble: box(".chat-bubble"), badge: box(".arca-reaction"), copy: box('button[aria-label="Copy message"]') };
    });
    states[name] = boxes;
    if (out) {
      const y = Math.floor(boxes.bubble.top) - 12;
      const clip = { x: Math.floor(boxes.bubble.right) - 236, y, width: 260, height: Math.ceil(boxes.badge.bottom) + 8 - y };
      writeFileSync(join(out, `${name}.png`), (await wc.capturePage(clip)).toPNG());
    }
    return boxes;
  };
  try {
    if (out) mkdirSync(out, { recursive: true });
    await win.loadURL(`http://127.0.0.1:${Number(port)}/e2e/chat-polish.html?view=work&lang=en&character=blush&chatColor=blush`);
    wc.debugger.attach("1.3");
    await wc.debugger.sendCommand("Emulation.setFocusEmulationEnabled", { enabled: true });
    await wait(r => r?.querySelector('button[aria-label="Copy message"]'));
    await wc.executeJavaScript("document.fonts.ready.then(() => true)");
    await inRow(r => r.scrollIntoView({ block: "center", behavior: "instant" }));
    await wait(r => !r.matches(":hover") && getComputedStyle(r.querySelector(".message-actions")).opacity === "0");
    const { bubble, badge, copy } = await capture("idle");
    await move(bubble.x + bubble.width / 2, bubble.y + bubble.height / 2);
    await wait(r => r.matches(":hover") && getComputedStyle(r.querySelector(".message-actions")).opacity === "1");
    await capture("hover");

    await move(0, 0);
    await wc.executeJavaScript(`document.querySelector(".chat-files").focus({ preventScroll: true })`);
    await press("Tab", 9);
    await wait(r => !r.matches(":hover") && r.querySelector(".message-actions button:focus-visible") && getComputedStyle(r.querySelector(".message-actions")).opacity === "1");
    await capture("focus");
    await press("Enter", 13);
    await wait(r => r.querySelector('[role="status"]')?.textContent === "Copied");
    assert.equal(await wc.executeJavaScript(`sessionStorage.getItem("chatPolishCopy")`), text);
    await capture("copied");
    if (out) writeFileSync(join(out, "geometry.json"), JSON.stringify(states, null, 2) + "\n");

    assert.equal(badge.top - bubble.bottom, 6, "the reaction stands under the bubble, apart from it");
    assert.equal(bubble.right - badge.right, 10, "and near its end");
    assert.ok(copy.right < badge.left && copy.top >= badge.top && copy.bottom <= badge.bottom, "Copy stands beside the reaction");
    for (const name of ["hover", "focus", "copied"]) assert.deepEqual(states[name], states.idle, `geometry changed on ${name}`);
    assert.equal(win.isVisible() || win.isFocused(), false);
    console.log("PASS: Copy wrote the message and all four layouts match.");
  } finally { win.destroy(); }
}

app.whenReady().then(check).then(() => app.exit(0), error => { console.error(error); app.exit(1); });
