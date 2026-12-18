/* global console */
// Screenshots of the Select fixture in Chromium at 2x: closed, each select opened by a real click,
// light and dark. Run with the dev server up: `vite --config e2e/memory-write.vite.config.ts`,
// then `node e2e/select-shots.mjs <out>` (SHOT_LANG=ko for Korean, SHOT_ZOOM=1.25 for a zoomed page).
import { chromium } from "playwright";
const out = process.argv[2] ?? ".";
const lang = process.env.SHOT_LANG ?? "en";
const zoom = process.env.SHOT_ZOOM ?? "1";
const base = "http://127.0.0.1:1432/e2e/select.html";
const scenes = ["closed", "role", "language", "year", "due"];
const browser = await chromium.launch();
for (const theme of ["light", "dark"]) {
  for (const scene of scenes) {
    const page = await browser.newPage({ viewport: { width: 760, height: 460 }, deviceScaleFactor: 2, colorScheme: theme, reducedMotion: "no-preference" });
    page.on("pageerror", (e) => console.error(scene, theme, e.message));
    await page.goto(`${base}?theme=${theme}&lang=${lang}&zoom=${zoom}`);
    await page.waitForSelector("body[data-ready='1']", { timeout: 15000 });
    if (scene !== "closed") {
      await page.locator(`[data-shot='${scene}'] button`).click();
      await page.waitForSelector(".select-popover:not([data-entering])");
      await page.waitForTimeout(300);
    }
    await page.screenshot({ path: `${out}/select-${scene}-${theme}-${lang}.png` });
    await page.close();
    console.log(`select-${scene}-${theme}-${lang}.png`);
  }
}
await browser.close();
