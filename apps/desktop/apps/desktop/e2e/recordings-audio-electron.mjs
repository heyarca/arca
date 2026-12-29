/* global console */
// Native Electron renderer proof for recordings-split.html?audio. Serve the
// fixture with e2e/polish-1204.vite.config.ts and run this as Electron's entry:
//   <electron-binary> /absolute/path/e2e/recordings-audio-electron.mjs <output-directory>
// This never opens the installed app or uses a product profile or backend.
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { app, BrowserWindow } from "electron";

app.setPath("userData", mkdtempSync(join(tmpdir(), "arca-recordings-audio-proof-")));
const out = resolve(process.argv[2] ?? "recordings-audio-proof");
const recordingPage = "http://127.0.0.1:1431/e2e/recordings-split.html?audio";

async function proof(theme) {
  const win = new BrowserWindow({
    show: false, focusable: false, width: 1440, height: 900, useContentSize: true,
    webPreferences: { backgroundThrottling: false, contextIsolation: true, sandbox: true, partition: `recording-audio-${theme}` },
  });
  const contents = win.webContents;
  contents.setAudioMuted(true);
  const js = (code, userGesture = false) => contents.executeJavaScript(code, userGesture);
  const wait = (condition) => js(`new Promise((resolve, reject) => {
    const start = performance.now();
    const check = () => {
      if (${condition}) return resolve(true);
      if (performance.now() - start > 10000) return reject(Error(${JSON.stringify(condition)}));
      requestAnimationFrame(check);
    };
    check();
  })`);
  const click = (selector) => js(`document.querySelector(${JSON.stringify(selector)}).click()`, true);
  const screenshot = async (name) => {
    await js("new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
    writeFileSync(join(out, `${name}-${theme}.png`), (await contents.capturePage()).toPNG());
  };
  const input = (name, params) => contents.debugger.sendCommand(`Input.${name}`, params);
  try {
    assert.equal(win.isVisible(), false);
    contents.debugger.attach("1.3");
    await win.loadURL(`${recordingPage}&theme=${theme}`);
    await wait('document.querySelectorAll(".recording-audio-wave rect").length > 10');
    await js("document.fonts.ready.then(() => true)");
    assert.equal(await js('document.querySelector(".swiftLib-noteTitle").textContent'), "Synthetic recording with failed notes");
    assert.equal(await js('document.querySelector(".meeting-progress h3").textContent'), "Could not finish");
    // The model's own error is never shown.
    assert.equal(await js('document.querySelector(".meeting-document").textContent.includes("Synthetic note generation error")'), false);
    const dimensions = await js(`(() => {
      const wave = document.querySelector(".recording-audio-wave");
      const firstBar = wave.querySelector("rect");
      const barHeights = [...wave.children].map((rect) => rect.height.baseVal.value);
      return {
        distinctBarHeights: new Set(barHeights).size,
        unplayedFill: getComputedStyle(firstBar).fill,
        playerHeight: document.querySelector(".recording-audio-bar").getBoundingClientRect().height,
        playButton: document.querySelector(".recording-audio-toggle").getBoundingClientRect().width,
      };
    })()`);
    assert.ok(dimensions.distinctBarHeights > 10);
    assert.equal(dimensions.unplayedFill, theme === "light" ? "rgb(195, 198, 206)" : "rgb(74, 77, 85)");
    assert.equal(dimensions.playerHeight, 48);
    assert.equal(dimensions.playButton, 32);
    const decoded = await js(`(async () => {
      const media = document.querySelector("audio");
      const wav = await fetch(media.currentSrc).then((response) => response.arrayBuffer());
      const buffer = await new OfflineAudioContext(2, 1, 8000).decodeAudioData(wav);
      const peaks = (channel, seconds) => Math.max(...buffer.getChannelData(channel).subarray(seconds * 8000, (seconds + 1) * 8000).map(Math.abs));
      return { duration: media.duration, channels: buffer.numberOfChannels, micAt8: peaks(0, 8), systemAt8: peaks(1, 8), systemAt13: peaks(1, 13) };
    })()`);
    assert.equal(decoded.duration, 16);
    assert.equal(decoded.channels, 2);
    assert.ok(decoded.micAt8 > 0.03);
    assert.equal(decoded.systemAt8, 0);
    assert.ok(decoded.systemAt13 > 0.03);

    await click(".recording-audio-toggle");
    await wait('document.querySelector("audio").currentTime > 0.12');
    assert.equal(await js('document.querySelector(".recording-audio-toggle").getAttribute("aria-label")'), "Pause");
    await click('[role="tab"]:last-child');
    await click('[aria-label="Seek to 0:04"]');
    await wait('!document.querySelector("audio").paused && document.querySelector("audio").currentTime > 4.1');
    await click(".recording-audio-toggle");
    await wait('document.querySelector("audio").paused');
    await click('[aria-label="Seek to 0:02"]');
    assert.equal(await js('document.querySelector("audio").currentTime'), 2);
    await click("#segment-3 .recording-audio-segment-text");
    assert.equal(await js('document.querySelector("audio").currentTime'), 13);
    assert.equal(await js('document.querySelector("#segment-2 button") === null'), true);
    const rect = await js('document.querySelector(".recording-audio-seek input").getBoundingClientRect().toJSON()');
    const y = rect.y + rect.height / 2;
    const from = rect.x + rect.width * 0.5;
    const to = rect.x + rect.width * 0.75;
    await input("dispatchMouseEvent", { type: "mousePressed", button: "left", buttons: 1, clickCount: 1, x: from, y });
    await input("dispatchMouseEvent", { type: "mouseMoved", button: "left", buttons: 1, x: to, y });
    await input("dispatchMouseEvent", { type: "mouseReleased", button: "left", buttons: 0, clickCount: 1, x: to, y });
    const draggedTo = await js('document.querySelector("audio").currentTime');
    assert.ok(Math.abs(draggedTo - 12) < 0.2, `Expected 75% of the recording after drag, got ${draggedTo}`);
    await input("dispatchKeyEvent", { type: "rawKeyDown", key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
    await input("dispatchKeyEvent", { type: "keyUp", key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
    const seekedTo = await js('document.querySelector("audio").currentTime');
    assert.ok(Math.abs(seekedTo - (draggedTo - 0.8)) < 0.02, `Expected a 5% keyboard seek, got ${seekedTo}`);
    assert.equal(await js('document.querySelector("audio").paused'), true);
    await screenshot("recording-player");

    await click(".recording-audio-toggle");
    await wait('!document.querySelector("audio").paused');
    await js('window.oldFixtureAudio = document.querySelector("audio"); true');
    await click(".meeting-list li:nth-child(2) button");
    await wait('document.querySelector(".swiftLib-noteTitle")?.textContent.includes("without audio")');
    await click('[role="tab"]:last-child');
    await wait('document.querySelector(".recording-audio-status")?.textContent.includes("not available")');
    assert.equal(await js('window.oldFixtureAudio.paused && !window.oldFixtureAudio.hasAttribute("src") && !document.querySelector("audio")'), true);
    await screenshot("recording-audio-missing");

    await click(".meeting-list li:nth-child(3) button");
    await wait('document.querySelector(".recording-audio-seek")?.dataset.waveform === "false"');
    assert.equal(await js('document.querySelector("audio").duration'), 16);
    await screenshot("recording-audio-fallback");
    return { ...dimensions, decoded, draggedTo, seekedTo };
  } finally {
    win.destroy();
  }
}

// Keep the process alive between the two isolated fixture windows.
app.setActivationPolicy("accessory");
app.on("window-all-closed", () => {});
app.whenReady().then(async () => {
  app.dock?.hide();
  mkdirSync(out, { recursive: true });
  const results = { light: await proof("light"), dark: await proof("dark") };
  writeFileSync(join(out, "report.json"), JSON.stringify(results, null, 2));
  console.log(JSON.stringify(results, null, 2));
  app.exit(0);
}).catch((error) => {
  console.error(error);
  app.exit(1);
});
