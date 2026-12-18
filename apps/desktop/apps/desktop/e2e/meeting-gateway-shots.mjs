/* global console */
// Screenshots of Settings → Recording & notes with the AI Gateway form. Run with the fixture's dev
// server up: `vite --config e2e/memory-write.vite.config.ts`, then `node e2e/meeting-gateway-shots.mjs <out>`.
import { chromium } from "playwright";
const out = process.argv[2] ?? ".";
const base = "http://127.0.0.1:1432/e2e/meeting-gateway.html";
const browser = await chromium.launch();
for (const lang of ["en", "ko"]) {
  for (const [scene, theme] of [["default", "light"], ["remote", "light"], ["remote", "dark"], ["failed", "light"]]) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 860 }, deviceScaleFactor: 2, colorScheme: theme });
    page.on("pageerror", (e) => console.error(scene, theme, e.message));
    await page.goto(`${base}?scene=${scene}&theme=${theme}&lang=${lang}`);
    await page.waitForSelector("body[data-ready='1']", { timeout: 15000 });
    const name = `meeting-gateway-${scene}-${theme}-${lang}.png`;
    await page.screenshot({ path: `${out}/${name}` });
    await page.close();
    console.log(name);
  }
}
await browser.close();
