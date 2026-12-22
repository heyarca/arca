/* global console, innerWidth */
// Captures the live-meeting-people fixture in Chrome. Start the fixture server first:
//   pnpm exec vite --config e2e/memory-write.vite.config.ts   (serves e2e/live-meeting-people.html)
// Usage: node e2e/live-meeting-people-shots.mjs <out-dir> [playwright-core path]
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const out = resolve(process.argv[2] ?? "shots");
const { chromium } = createRequire(import.meta.url)(process.argv[3] ?? "playwright-core");
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ channel: "chrome", headless: true });
for (const [name, scene, theme, lang, width] of [
  ["people-light-en", "people", "light", "en", 1080],
  ["people-dark-ko", "people", "dark", "ko", 1080],
  ["naming-light-en", "people", "light", "en", 1080],
  ["access-light-ko", "access", "light", "ko", 1080],
  ["narrow-light-ko", "people", "light", "ko", 560],
]) {
  const page = await browser.newPage({ viewport: { width, height: 560 }, deviceScaleFactor: 2, colorScheme: theme });
  page.on("pageerror", (error) => console.error(name, error.message));
  await page.goto(`http://127.0.0.1:1432/e2e/live-meeting-people.html?scene=${scene}&theme=${theme}&lang=${lang}`);
  await page.getByRole("button", { name: /Recording now|녹음 중/ }).first().click();
  await page.locator(".live-people").waitFor();
  if (name.startsWith("naming")) await page.locator("[data-unnamed]").click();
  if (await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)) console.error(name, "scrolls sideways");
  await page.screenshot({ path: resolve(out, `${name}.png`) });
  await page.close();
  console.log(name);
}
await browser.close();
