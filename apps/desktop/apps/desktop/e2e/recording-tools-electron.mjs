/* global console */
// Serve recordings-split.html with e2e/polish-1204.vite.config.ts, then run
// Electron /absolute/path/e2e/recording-tools-electron.mjs <output-directory>.
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { app, BrowserWindow } from "electron";

app.setPath("userData", mkdtempSync(join(tmpdir(), "arca-recording-tools-proof-")));
app.setActivationPolicy("accessory");
app.on("window-all-closed", () => {});
const out = resolve(process.argv[2] ?? "recording-tools-proof");
const url = "http://127.0.0.1:1431/e2e/recordings-split.html?tools";

async function proof(theme) {
  const win = new BrowserWindow({ show: false, focusable: false, width: 1440, height: 900, useContentSize: true,
    webPreferences: { backgroundThrottling: false, contextIsolation: true, sandbox: true, partition: `recording-tools-${theme}` } });
  const contents = win.webContents;
  contents.setAudioMuted(true);
  const js = code => contents.executeJavaScript(code, true);
  const wait = condition => js(`new Promise((resolve, reject) => {
    const start = performance.now();
    const check = () => {
      if (${condition}) return resolve(true);
      if (performance.now() - start > 10000) return reject(Error(${JSON.stringify(condition)}));
      requestAnimationFrame(check);
    };
    check();
  })`);
  const click = selector => js(`document.querySelector(${JSON.stringify(selector)}).click()`);
  const named = (selector, text) => js(`[...document.querySelectorAll(${JSON.stringify(selector)})].find(node => node.textContent.trim() === ${JSON.stringify(text)}).click()`);
  const key = (name, code) => contents.debugger.sendCommand("Input.dispatchKeyEvent", { type: "rawKeyDown", key: name, code: name, windowsVirtualKeyCode: code });
  const measure = name => js(`window.recordingFixtureEvents[${JSON.stringify(name)}]`);
  const shot = async name => {
    await js("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
    const image = await contents.capturePage();
    writeFileSync(join(out, `${name}-${theme}.png`), image.toPNG());
  };
  const selectTab = '[role="tab"]:last-child';
  const actions = '[aria-label="Note actions"]';
  const transcript = '[aria-label="Transcript actions"]';
  const confirm = '.recording-tools-delete button[data-danger]';
  const context = () => js(`(() => { const row = document.querySelector('.meeting-list button');
    const { x, y } = row.getBoundingClientRect();
    row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x + 24, clientY: y + 16 })); })()`);
  const enabled = text => wait(`[...document.querySelectorAll('[role="menuitem"]')].some(node => node.textContent.trim() === ${JSON.stringify(text)} && node.getAttribute('aria-disabled') !== 'true')`);
  try {
    assert.equal(win.isVisible(), false);
    contents.debugger.attach("1.3");
    await win.loadURL(`${url}&theme=${theme}`);
    await wait('document.querySelectorAll(".recording-tools-header-actions button").length === 3 && document.querySelector(".recording-audio-wave rect")');
    await js("document.fonts.ready.then(() => true)");
    assert.deepEqual(await js('[...document.querySelectorAll(".recording-tools-header-actions button")].map(x => x.getBoundingClientRect().width)'), [43, 43, 43]);
    assert.equal(await js('document.querySelector(".swiftLib-titlePill").textContent'), "Synthetic release handoff");
    await shot("header");
    await click('[aria-label="Share notes"]');
    assert.match((await measure("shares"))[0], /Original synthetic summary\./);

    await click(actions);
    await shot("note-menu");
    assert.equal(await js('document.activeElement.textContent'), "Copy for Slack");
    await key("End", 35);
    assert.equal(await js('document.activeElement.textContent'), "Redo speakers");
    await key("Escape", 27);
    await wait('document.activeElement.getAttribute("aria-label") === "Note actions" && !document.querySelector("[role=menu]")');

    await click('[aria-label="Ask Arca about this"]');
    await wait('document.querySelector(".meeting-chat-sheet[open]") && window.recordingFixtureEvents.reads.length === 1');
    assert.deepEqual(await measure("reads"), ["tools-ready"]);
    assert.deepEqual(await measure("asks"), []);
    await shot("empty-chat");
    await contents.debugger.sendCommand("Input.insertText", { text: "When did the team agree to start?" });
    assert.deepEqual(await measure("asks"), []);
    await click('.meeting-chat-sheet button[type="submit"]');
    await wait('document.querySelector(".meeting-chat-answer")?.textContent.includes("Friday")');
    assert.deepEqual(await measure("asks"), [{ id: "tools-ready", question: "When did the team agree to start?" }]);
    await shot("meeting-chat");
    await click('.meeting-chat-header button');
    await wait('!document.querySelector(".meeting-chat-sheet[open]")');

    await click(actions);
    await named('[role="menuitem"]', "Summarize again");
    await wait('document.querySelector(".meeting-actions-status")?.textContent === "Summary updated."');
    await wait('document.querySelector("[data-note-ref=summary]")?.textContent.includes("Updated synthetic summary.")');
    assert.deepEqual(await measure("summaries"), [["tools-ready", "note-v1"]]);

    await click(selectTab);
    await click('[aria-label="Edit speaker: Microphone"]');
    await wait('document.querySelector(".meeting-speaker-dialog[open]")');
    await shot("speaker-edit");
    await contents.debugger.sendCommand("Input.insertText", { text: "Synthetic Alex" });
    await click('.meeting-speaker-dialog button[type="submit"]');
    await wait(`document.querySelector('[aria-label="Edit speaker: Synthetic Alex"]')`);
    assert.deepEqual(await measure("renames"), [["tools-ready", "speaker-v1", "source:mic", "Synthetic Alex"]]);
    await click('[aria-label="Seek to 0:02"]');
    assert.equal(await js('document.querySelector("audio").currentTime'), 2);
    assert.equal(await js('document.querySelector("audio").paused'), true);
    await shot("edited-speaker-and-seek");

    await context();
    await enabled("Copy transcript");
    await shot("recording-context");
    await named('[role="menuitem"]', "Copy transcript");
    assert.match((await measure("copies"))[0], /Synthetic Alex.*Migrate the synthetic report/);
    await context();
    await enabled("Export as Markdown (.md)");
    await named('[role="menuitem"]', "Export as Markdown (.md)");
    assert.equal(await js('document.querySelector(".recording-tools-notice")?.textContent !== "Transcript saved."'), true);
    await context();
    await enabled("Export as text (.txt)");
    await named('[role="menuitem"]', "Export as text (.txt)");
    await wait('[...document.querySelectorAll(".recording-tools-notice")].some(x => x.textContent === "Transcript saved.")');
    const saves = await measure("saves");
    assert.deepEqual(saves.map(x => x.format), ["md", "txt"]);
    assert.match(saves[1].text, /Synthetic Alex \(00:00:02\): Migrate the synthetic report\./);

    await context();
    await named('[role="menuitem"]', "Delete recording");
    await wait('document.querySelector(".recording-tools-delete[open]")');
    assert.equal(await js('document.activeElement.textContent'), "Cancel");
    await shot("confirm-delete");
    await named('.recording-tools-delete button', "Cancel");
    assert.deepEqual(await measure("removes"), []);
    assert.equal(await js('document.activeElement === document.querySelector(".meeting-list button")'), true);
    await context();
    await named('[role="menuitem"]', "Delete recording");
    await click(confirm);
    await wait('document.querySelector(".swiftLib-noteTitle")?.textContent === "Synthetic notes failure"');
    assert.deepEqual(await measure("removes"), ["tools-ready"]);
    assert.equal(await js(`Boolean(document.querySelector('[aria-label="Ask Arca about this"]'))`), true);
    assert.equal(await js(`document.querySelector('[aria-label="Share notes"]')`), null);
    await click(selectTab);
    await click(actions);
    await enabled("Summarize again");
    await key("Escape", 27);
    await click(transcript);
    await enabled("Copy transcript");
    await shot("failed-transcript");
    await key("Escape", 27);
    await click('[aria-label="Seek to 0:04"]');
    assert.equal(await js('document.querySelector("audio").currentTime'), 4);
    win.setContentSize(900, 648);
    await wait('innerWidth === 900');
    await js("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
    await click(transcript);
    await enabled("Copy transcript");
    assert.equal(await js(`(() => {
      const title = document.querySelector('.swiftLib-titlePill').getBoundingClientRect();
      const menu = document.querySelector('[role=menu]').getBoundingClientRect();
      return title.width > 75 && menu.left >= 8 && menu.right <= innerWidth - 8;
    })()`), true);
    await shot("narrow-transcript");
    return { reads: await measure("reads"), asks: await measure("asks"), summaries: await measure("summaries"), renames: await measure("renames"), saves: saves.map(x => x.format), removed: await measure("removes") };
  } finally {
    win.destroy();
  }
}

app.whenReady().then(async () => {
  app.dock?.hide();
  mkdirSync(out, { recursive: true });
  const results = { light: await proof("light"), dark: await proof("dark") };
  writeFileSync(join(out, "report.json"), JSON.stringify(results, null, 2));
  console.log(JSON.stringify(results, null, 2));
  app.exit(0);
}).catch(error => { console.error(error); app.exit(1); });
