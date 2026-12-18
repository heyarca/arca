// Run from desktop/ with the workspace's Electron and Vite.
// Build: pnpm --filter @arca/desktop exec node ../../scripts/long-chat-bench.mjs build /tmp/arca-chat-base
// Run: pnpm --filter @arca/electron exec electron ../../scripts/long-chat-bench.mjs /tmp/arca-chat-base
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve, join } from "node:path";

if (process.argv[2] === "build") {
  const { build } = await import(new URL("../apps/desktop/node_modules/vite/dist/node/index.js", import.meta.url));
  await build({
    configFile: false,
    base: "./",
    esbuild: { jsx: "automatic" },
    build: {
      outDir: resolve(process.argv[3]),
      rollupOptions: { input: "e2e/long-chat.html" },
    },
  });
} else {
  void benchmark();
}

async function benchmark() {
  const { app, BrowserWindow } = await import("electron");
  const profile = mkdtempSync(join(tmpdir(), "arca-long-chat-"));
  app.setPath("userData", profile);
  const timeout = setTimeout(() => { console.error("Long chat benchmark timed out"); app.exit(1); }, 90000);
  app.on("window-all-closed", () => {});
  await app.whenReady();
  try {
    for (const arg of process.argv.slice(2)) {
      const [dir, mode] = arg.split(":");
      const win = new BrowserWindow({ width: 1280, height: 900, show: false, webPreferences: { backgroundThrottling: false } });
      try {
        const page = win.webContents;
        const run = (fn, ...args) => page.executeJavaScript(`(${fn})(...${JSON.stringify(args)})`);
        await win.loadFile(resolve(dir, "e2e/long-chat.html"));
        win.showInactive();
        page.debugger.attach();
        const cdp = (name, params) => page.debugger.sendCommand(name, params);
        await cdp("Performance.enable");
        const names = ["TaskDuration", "ScriptDuration", "LayoutDuration", "RecalcStyleDuration"];
        const counters = async () => Object.fromEntries((await cdp("Performance.getMetrics")).metrics.map(({ name, value }) => [name, value]));
        const measure = async (work) => {
          const start = await counters();
          const values = await work();
          const end = await counters();
          return { ...values, ...Object.fromEntries(names.map(name => [name, +((end[name] - start[name]) * 1000).toFixed(2)])) };
        };
        await run(async () => {
          const frames = async (until) => {
            const end = performance.now() + 8000;
            while (!until()) {
              if (performance.now() > end) throw Error("Fixture timed out");
              await new Promise(requestAnimationFrame);
            }
          };
          await frames(() => document.querySelector('.thread-row[aria-label="Long chat benchmark"]'));
        });
        const initial = await measure(() => run(async () => {
          const button = document.querySelector('.thread-row[aria-label="Long chat benchmark"]');
          const start = performance.now();
          button.click();
          for (let i = 0; i < 240 && document.querySelectorAll(".thread-messages > li").length !== 500; i++) {
            await new Promise(requestAnimationFrame);
          }
          const rows = document.querySelectorAll(".thread-messages > li").length;
          const codes = document.querySelectorAll(".thread-messages pre").length;
          const workLogs = document.querySelectorAll(".thread-messages .work-log").length;
          if (rows !== 500 || !codes || !workLogs) throw Error(`Incomplete fixture: ${rows}/${codes}/${workLogs}`);
          await new Promise(requestAnimationFrame);
          return { elapsedMs: Math.round(performance.now() - start), rows, codes, workLogs };
        }));
        const events = [];
        let traceComplete;
        if (mode === "trace") {
          traceComplete = new Promise((resolve) => page.debugger.on("message", (_event, method, params) => {
            if (method === "Tracing.dataCollected") events.push(...params.value);
            if (method === "Tracing.tracingComplete") resolve();
          }));
          await cdp("Tracing.start", { categories: "devtools.timeline,blink,cc", transferMode: "ReportEvents" });
        }
        const scroll = await measure(() => run(async () => {
          const el = document.querySelector(".thread");
          el.scrollTop = 0;
          await new Promise(requestAnimationFrame);
          await new Promise(requestAnimationFrame);
          const max = el.scrollHeight - el.clientHeight;
          if (max < 1000) throw Error("Fixture did not overflow");
          const start = performance.now();
          let previous = start, longest = 0, longFrames = 0;
          for (let frame = 0; frame <= 120; frame++) {
            el.scrollTop = max * frame / 120;
            await new Promise(requestAnimationFrame);
            const now = performance.now(), interval = now - previous;
            longest = Math.max(longest, interval);
            longFrames += Number(interval > 25);
            previous = now;
          }
          if (Math.abs(el.scrollTop - (el.scrollHeight - el.clientHeight)) > 2) throw Error("Scroll incomplete");
          return { elapsedMs: Math.round(previous - start), longFrames, longestMs: Math.round(longest), distance: max };
        }));
        if (mode === "trace") {
          await cdp("Tracing.end");
          await traceComplete;
          writeFileSync(resolve(dir, "scroll.trace.json"), JSON.stringify({ traceEvents: events }));
        }
        if (mode === "trace") { await cdp("Profiler.enable"); await cdp("Profiler.start"); }
        const stream = await measure(async () => {
          await run(() => document.querySelector(".composer textarea").focus());
          await page.insertText("Benchmark stream");
          return run(async () => {
            const submit = document.querySelector(".composer .send-button");
            if (submit.disabled) throw Error("Fixture composer is disabled");
            const start = performance.now();
            submit.click();
            const el = document.querySelector(".thread");
            let sawFade = false, pinned = false, readerHeld = false, movedUp = false;
            let previous, longFrames = 0, longestMs = 0;
            for (let frame = 0; frame < 360; frame++) {
              const now = await new Promise(requestAnimationFrame);
              if (previous !== undefined) {
                longFrames += Number(now - previous > 25);
                longestMs = Math.max(longestMs, now - previous);
              }
              previous = now;
              const pending = document.querySelector('[data-message-id="pending-reply"]');
              if (pending?.textContent.includes("token-6") && el.scrollHeight - el.clientHeight - el.scrollTop < 4) pinned = true;
              sawFade ||= Boolean(pending && getComputedStyle(pending.querySelector(".arca-markdown")).maskImage !== "none");
              if (pinned && !movedUp && pending?.textContent.includes("token-12")) {
                el.scrollTop = 100;
                el.dispatchEvent(new Event("scroll"));
                movedUp = true;
              }
              if (movedUp && pending?.textContent.includes("token-24")) readerHeld = Math.abs(el.scrollTop - 100) < 2;
              if (document.querySelector('[data-message-id="completed-reply"]')?.textContent.includes("token-48")) {
                if (el.querySelectorAll(".thread-messages > li").length !== 502 || !readerHeld || !sawFade || Math.abs(el.scrollTop - 100) > 2) throw Error(JSON.stringify({ pinned, readerHeld, sawFade, top: el.scrollTop, rows: el.querySelectorAll(".thread-messages > li").length }));
                return { elapsedMs: Math.round(performance.now() - start), pinned, readerHeld, sawFade, longFrames, longestMs: Math.round(longestMs) };
              }
            }
            throw Error("Stream incomplete");
          });
        });
        if (mode === "trace") {
          writeFileSync(resolve(dir, "stream.cpuprofile"), JSON.stringify((await cdp("Profiler.stop")).profile));
        }
        const interactions = await run(async () => {
          const selection = document.getSelection();
          const el = document.querySelector(".thread");
          const user = el.querySelector('[data-message-id="message-0"] .arca-markdown p');
          const assistant = el.querySelector('[data-message-id="message-1"] .arca-markdown h2');
          const offscreen = user.getBoundingClientRect().bottom < el.getBoundingClientRect().top;
          window.dispatchEvent(new KeyboardEvent("keydown", { key: "f", metaKey: true }));
          await new Promise(requestAnimationFrame);
          const search = document.querySelector(".thread-search");
          if (!offscreen || document.activeElement !== search) throw Error("Offscreen search did not open");
          Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(search, "offscreen benchmark phrase");
          search.dispatchEvent(new Event("input", { bubbles: true }));
          for (let i = 0; i < 120 && !document.querySelector("[data-snippet]"); i++) await new Promise(requestAnimationFrame);
          if (!document.querySelector("[data-snippet]")?.textContent.includes("offscreen benchmark phrase")) throw Error("Search missed the offscreen message");

          el.scrollTop = 0;
          await new Promise(requestAnimationFrame);
          const range = document.createRange();
          range.selectNodeContents(user);
          selection.removeAllRanges();
          selection.addRange(range);
          document.dispatchEvent(new Event("selectionchange"));
          await new Promise(requestAnimationFrame);
          const actions = Array.from(document.querySelectorAll(".gesture-highlight-action"), button => button.textContent);
          if (!["Remember", "Taste", "Execute"].every(label => actions.some(text => text.includes(label)))) throw Error("Highlight actions missing");

          range.setEndAfter(assistant);
          selection.removeAllRanges();
          selection.addRange(range);
          if (!selection.toString().includes("offscreen benchmark phrase") || !selection.toString().includes("Results 1")) throw Error("Cross-message selection failed");
          selection.removeAllRanges();
          const reaction = assistant.closest("li").querySelector(".gesture-reaction");
          reaction.click();
          await new Promise(requestAnimationFrame);
          if (reaction.getAttribute("aria-pressed") !== "true") throw Error("Reaction was not added");
          reaction.click();
          await new Promise(requestAnimationFrame);
          if (reaction.getAttribute("aria-pressed") !== "false") throw Error("Reaction was not removed");
          return { offscreenSearch: true, highlightActions: true, crossMessageSelection: true, reactionToggle: true };
        });
        console.log(JSON.stringify({ dir, mode: mode ?? "measure", initial, scroll, stream, interactions }));
      } finally { win.destroy(); }
    }
  } catch (error) {
    console.error(error);
    process.exitCode = 1;
  } finally {
    clearTimeout(timeout);
    try { rmSync(profile, { force: true, recursive: true, maxRetries: 3 }); } catch (error) { console.error(error); }
    app.exit(process.exitCode ?? 0);
  }
}
