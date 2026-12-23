/* global Buffer, console, setTimeout */
// Speech into the message box with the app's own microphone path and speech model, and no microphone.
// From desktop/, serve `pnpm --filter @arca/desktop exec vite --config e2e/polish-1204.vite.config.ts`.
// Then: pnpm --filter @arca/electron exec electron ../desktop/e2e/chat-dictate-electron.mjs <talk-decoder> <model.bin> <voice.wav> <en|ko> [output-dir] [port]
// The voice is a synthetic one, for example `say -o voice.aiff "Compare the plans. [[slnc 1200]] Then write a summary."` as
// 16-bit WAV, with twenty seconds of silence behind it because the fake microphone plays it over and over.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { app, BrowserWindow, ipcMain } from "electron";

const [decoder, model, voice, lang, out, port = "1431"] = process.argv.slice(process.argv.findIndex((a) => a.endsWith("chat-dictate-electron.mjs")) + 1);
app.commandLine.appendSwitch("use-fake-device-for-media-stream");
app.commandLine.appendSwitch("use-file-for-fake-audio-capture", voice);
// Only so that Chromium's audio process may read that file. The page keeps its own sandbox.
app.commandLine.appendSwitch("disable-features", "AudioServiceSandbox");
const profile = mkdtempSync(join(tmpdir(), "arca-dictate-"));
app.setPath("userData", profile);
if (process.platform === "darwin") app.setActivationPolicy("prohibited");

async function check() {
  // The same pipe as the daemon's (meetings/inference.rs): a byte count, then 16 kHz samples; one line comes back.
  const worker = spawn(decoder, [model], { stdio: ["pipe", "pipe", "ignore"] });
  const lines = createInterface({ input: worker.stdout })[Symbol.asyncIterator]();
  assert.equal((await lines.next()).value, "ready");
  const heard = [];
  let turn = Promise.resolve();
  ipcMain.handle("recognize", (_event, wav) => turn = turn.then(async () => {
    const pcm = Buffer.from(wav).subarray(44), size = Buffer.alloc(4);
    size.writeUInt32LE(pcm.length);
    worker.stdin.write(size); worker.stdin.write(pcm);
    const said = JSON.parse((await lines.next()).value);
    heard.push({ seconds: pcm.length / 32000, ...said });
    return said;
  }));
  const preload = join(profile, "preload.cjs");
  writeFileSync(preload, `const { contextBridge, ipcRenderer } = require("electron");
    contextBridge.exposeInMainWorld("polishSpeech", { recognize: (wav) => ipcRenderer.invoke("recognize", wav) });`);
  const win = new BrowserWindow({ show: false, focusable: false, width: 1000, height: 760, useContentSize: true,
    webPreferences: { sandbox: true, preload, backgroundThrottling: false } });
  win.webContents.setAudioMuted(true);
  win.webContents.session.setPermissionRequestHandler((_contents, permission, answer) => answer(permission === "media"));
  const js = (code) => win.webContents.executeJavaScript(code, true);
  const until = async (code, what) => {
    for (let i = 0; i < 300; i++) { if (await js(code)) return; await new Promise((r) => setTimeout(r, 100)); }
    throw new Error(`waited too long for ${what}`);
  };
  const shot = async (name) => {
    if (!out) return;
    mkdirSync(out, { recursive: true });
    await win.webContents.capturePage();
    await new Promise((r) => setTimeout(r, 200));
    writeFileSync(join(out, `${name}.png`), (await win.webContents.capturePage()).toPNG());
  };
  try {
    await win.loadURL(`http://127.0.0.1:${Number(port)}/e2e/chat-polish.html?view=main&lang=${lang === "ko" ? "ko" : "en"}`);
    const mic = `document.querySelector('.composer button[aria-pressed]:has(.icon):not([data-live="true"])')`;
    const text = `document.querySelector(".composer textarea").value`;
    await until(`Boolean(${mic})`, "the microphone button");
    await js("document.fonts.ready.then(() => 1)");
    await js(`${mic}.click(); 1`);
    await until(`document.querySelector('.composer-talk[data-phase="listening"]') !== null`, "the microphone");
    await until(`Number(document.querySelector(".talk-meter").style.getPropertyValue("--talk-level")) > 0`, "a voice");
    await shot("listening");
    await until(`${text}.length > 0`, "the first phrase");
    const first = await js(text);
    await until(`${text}.length > ${first.length}`, "the second phrase");
    const both = await js(text);
    await js(`document.querySelector(".composer-talk[data-phase]").click(); 1`);
    await until(`!document.querySelector(".composer-talk[data-phase]")`, "the end");
    await shot("written");
    console.log(JSON.stringify({ heard, first, both }, null, 1));
    assert.ok(both.startsWith(first + " "), "a phrase goes behind the one before it");
    assert.equal(await js(`document.querySelectorAll('li[data-role="user"]').length`), 2, "nothing was sent");
    console.log("PASS: what was said stands in the message box, unsent.");
  } finally { worker.kill(); win.destroy(); }
}

app.whenReady().then(check).then(() => app.exit(0), (error) => { console.error(error); app.exit(1); });
