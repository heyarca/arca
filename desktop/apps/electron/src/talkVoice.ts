import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { join } from "node:path";
import { ipcMain, type BrowserWindow, type IpcMainInvokeEvent } from "electron";

export function registerTalkVoice(window: () => BrowserWindow | null) {
  let voice: ChildProcessWithoutNullStreams | null = null;
  const stop = () => { voice?.kill(); voice = null; };
  function check(event: IpcMainInvokeEvent) {
    const main = window();
    if (!main || event.sender !== main.webContents || event.senderFrame !== main.webContents.mainFrame)
      throw new Error("Unknown Talk window");
  }
  ipcMain.handle("arca:talk-stop", event => { check(event); stop(); });
  ipcMain.handle("arca:talk-speak", (event, text: unknown, language: unknown) => {
    check(event);
    if (typeof text !== "string" || text.length > 2048 || typeof language !== "string" || language.length > 35)
      throw new Error("Invalid speech");
    stop();
    return new Promise<void>((resolve, reject) => {
      const child = spawn(join(process.resourcesPath, "talk-voice"), [], { stdio: "pipe" });
      voice = child;
      child.stdout.once("data", () => {
        if (voice === child && !event.sender.isDestroyed()) event.sender.send("arca:talk-speaking");
      });
      child.once("error", reject);
      child.stdin.on("error", () => {});
      child.once("close", (code, signal) => {
        if (voice === child) voice = null;
        if (signal || code === 0) resolve(); else reject(new Error("System voice unavailable"));
      });
      child.stdin.end(JSON.stringify({ text, language }));
    });
  });
  return stop;
}
