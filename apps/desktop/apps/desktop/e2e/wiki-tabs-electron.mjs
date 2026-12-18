/* global console, getComputedStyle */
// From desktop/, serve `pnpm --filter @arca/desktop exec vite --config e2e/memory-write.vite.config.ts`.
// Then: pnpm --filter @arca/electron exec electron ../desktop/e2e/wiki-tabs-electron.mjs [output-dir] [port]
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { app, BrowserWindow } from "electron";

const [out, port = "1432"] = process.argv.slice(2);
app.setPath("userData", mkdtempSync(join(tmpdir(), "arca-wiki-tabs-")));
if (process.platform === "darwin") app.setActivationPolicy("prohibited");

function measure() {
  const list = document.querySelector(".memory-segments");
  const tabs = [...list.querySelectorAll('[role="tab"]')];
  const rows = Object.values(Object.groupBy(tabs, tab => tab.offsetTop));
  const fits = list.scrollWidth === list.clientWidth && tabs.every(tab => {
    const text = document.createRange();
    text.selectNodeContents(tab);
    return tab.scrollWidth === tab.clientWidth && text.getBoundingClientRect().height <= parseFloat(getComputedStyle(tab).lineHeight);
  });
  return {
    width: document.querySelector(".swiftLib-list").offsetWidth,
    height: Math.ceil(list.getBoundingClientRect().bottom) + 12,
    rows: rows.map(row => row.length), fits,
  };
}

async function check() {
  if (out) mkdirSync(out, { recursive: true });
  const win = new BrowserWindow({ show: false, focusable: false, width: 1280, height: 800, webPreferences: { backgroundThrottling: false } });
  const js = code => win.webContents.executeJavaScript(code);
  const frame = () => js("new Promise(requestAnimationFrame)");
  for (const lang of ["en", "ko"]) for (const count of [5, 4]) {
    const params = `scene=wiki&lang=${lang}&theme=${lang === "ko" ? "dark" : "light"}${count === 4 ? "&withoutNotes" : ""}`;
    await win.loadURL(`http://127.0.0.1:${Number(port)}/e2e/memory-write.html?${params}`);
    await frame();
    await js("document.fonts.ready.then(() => true)");
    if (count === 5) await js(`document.querySelector('.memory-segments [role="tab"]:last-child').click()`);
    for (const [key, width] of [["Enter", 300], ["Home", 240], ["End", 560]]) {
      await js(`document.querySelector('[role="separator"]').dispatchEvent(new KeyboardEvent("keydown", { key: "${key}", bubbles: true }))`);
      // Let the resized list paint before reading geometry or capturing the frame.
      await frame();
      await frame();
      const { height, ...actual } = await js(`(${measure})()`);
      const rows = width === 560 || (width === 300 && count === 4) ? [count] : [count - 2, 2];
      assert.deepEqual(actual, { width, rows, fits: true }, `${lang} ${count} tabs at ${width}px`);
      if (out) {
        const image = await win.webContents.capturePage({ x: 0, y: 0, width, height });
        writeFileSync(join(out, `wiki-${lang}-${count}-${width}.png`), image.toPNG());
      }
    }
  }
  console.log("Wiki tabs fit narrow, default and wide lists in English and Korean.");
}

app.whenReady().then(check).then(() => app.exit(0), error => { console.error(error); app.exit(1); });
