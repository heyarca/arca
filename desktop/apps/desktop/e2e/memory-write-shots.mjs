/* global console, process */
// Screenshots of the Memory → Notes fixture in Chromium, light and dark. Run with the fixture's
// dev server up: `vite --config e2e/memory-write.vite.config.ts`, then `node e2e/memory-write-shots.mjs <out>`.
import { chromium } from "playwright";
const out = process.argv[2] ?? ".";
const base = "http://127.0.0.1:1432/e2e/memory-write.html";
const scenes = ["editor", "slash", "chips", "chat", "capture"];
const browser = await chromium.launch();
for (const theme of ["light", "dark"]) {
  for (const scene of scenes) {
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, colorScheme: theme, reducedMotion: "no-preference" });
    page.on("pageerror", (e) => console.error(scene, theme, e.message));
    await page.goto(`${base}?scene=${scene}&theme=${theme}&lang=${process.env.SHOT_LANG ?? "ko"}`);
    await page.waitForSelector("body[data-ready='1']", { timeout: 15000 });
    await page.screenshot({ path: `${out}/${scene}-${theme}.png` });
    await page.close();
    console.log(`${scene}-${theme}.png`);
  }
}
await browser.close();
