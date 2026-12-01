// Headless-Chromium scroll benchmark for e2e/long-chat.html (500 rows). Needs a playwright-core install + its browser.
// Build: pnpm --filter @arca/desktop exec node ../../scripts/long-chat-bench.mjs build /tmp/chat && (cd /tmp/chat && python3 -m http.server 8931)
// Run:   node scripts/long-chat-scroll-bench.mjs <playwright-core dir> http://127.0.0.1:8931 3
// env: DSF=2 (device scale), WHEEL=1 (real wheel events instead of scrollTop jumps), CSS / JS = injected overrides
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
const require = createRequire(process.argv[2] + "/");
const { chromium } = require("playwright-core");
const url = process.argv[3];
const runs = Number(process.argv[4] ?? 1);
const browser = await chromium.launch({ args: ["--disable-background-timer-throttling", "--disable-renderer-backgrounding"] });
const out = [];
const sel = '.thread-row[aria-label="Long chat benchmark"]';
const names = ["TaskDuration", "ScriptDuration", "LayoutDuration", "RecalcStyleDuration"];
for (let r = 0; r < runs; r++) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: Number(process.env.DSF ?? 1) });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => console.error("pageerror", e.message));
  if (process.env.JS) await page.addInitScript({ content: readFileSync(process.env.JS, "utf8") });
  await page.goto(url + "/e2e/long-chat.html");
  const cdp = await ctx.newCDPSession(page);
  await cdp.send("Performance.enable");
  if (process.env.CSS) await page.addStyleTag({ content: process.env.CSS });
  await page.waitForSelector(sel);
  await page.click(sel);
  await page.waitForFunction(() => document.querySelectorAll(".thread-messages > li").length === 500, null, { timeout: 30000 });
  await page.evaluate(() => new Promise(requestAnimationFrame));
  const counters = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map(({ name, value }) => [name, value]));
  const jump = () => page.evaluate(async () => {
    const el = document.querySelector(".thread");
    el.scrollTop = 0;
    await new Promise(requestAnimationFrame); await new Promise(requestAnimationFrame);
    const max = el.scrollHeight - el.clientHeight;
    const t0 = performance.now(); let prev = t0, longest = 0, longFrames = 0;
    for (let f = 0; f <= 120; f++) {
      el.scrollTop = max * f / 120;
      await new Promise(requestAnimationFrame);
      const now = performance.now(), d = now - prev;
      longest = Math.max(longest, d); longFrames += Number(d > 25); prev = now;
    }
    return { elapsedMs: Math.round(prev - t0), longFrames, longestMs: Math.round(longest), max };
  });
  const wheel = async () => {
    await page.evaluate(async () => { document.querySelector(".thread").scrollTop = 0; await new Promise(requestAnimationFrame); await new Promise(requestAnimationFrame); });
    await page.mouse.move(640, 450);
    const max = await page.evaluate(() => { const el = document.querySelector(".thread"); return el.scrollHeight - el.clientHeight; });
    const t0 = Date.now();
    await page.evaluate(() => { window.__f = []; let p = performance.now(); const tick = (n) => { window.__f.push(n - p); p = n; window.__raf = requestAnimationFrame(tick); }; window.__raf = requestAnimationFrame(tick); });
    for (let y = 0; y < max; y += 600) { await page.mouse.wheel(0, 600); await page.waitForTimeout(16); }
    await page.waitForTimeout(100);
    const f = await page.evaluate(() => { cancelAnimationFrame(window.__raf); return window.__f; });
    const sorted = f.slice().sort((a, b) => a - b);
    return { elapsedMs: Date.now() - t0, longFrames: f.filter((x) => x > 25).length, longestMs: Math.round(sorted.at(-1)), max };
  };
  const scrollOnce = async () => {
    const start = await counters();
    const v = await (process.env.WHEEL ? wheel() : jump());
    const end = await counters();
    return { ...v, ...Object.fromEntries(names.map((n) => [n, +((end[n] - start[n]) * 1000).toFixed(1)])) };
  };
  await scrollOnce(); // warm
  const res = [];
  for (let i = 0; i < 3; i++) res.push(await scrollOnce());
  out.push({ run: r + 1, nodes: (await counters()).Nodes, scrolls: res });
  await ctx.close();
}
await browser.close();
const med = (a) => a.slice().sort((x, y) => x - y)[Math.floor(a.length / 2)];
for (const o of out) console.log(JSON.stringify(o));
const all = out.flatMap((o) => o.scrolls);
console.log("MEDIAN", JSON.stringify(Object.fromEntries([...names, "elapsedMs", "longFrames", "longestMs"].map((k) => [k, med(all.map((s) => s[k]))]))));
