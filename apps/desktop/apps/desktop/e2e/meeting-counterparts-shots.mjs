/* global console, innerWidth */
// Captures the meeting-counterparts fixture in Chrome. Start the fixture server first:
//   pnpm exec vite --config e2e/memory-write.vite.config.ts   (serves e2e/meeting-counterparts.html)
// Usage: node e2e/meeting-counterparts-shots.mjs <out-dir> [playwright-core path]
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const out = resolve(process.argv[2] ?? "shots");
const { chromium } = createRequire(import.meta.url)(process.argv[3] ?? "playwright-core");
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ channel: "chrome", headless: true });
for (const [name, scene, theme, lang, width] of [
  ["voice-light-ko", "voice", "light", "ko", 1080],
  ["voice-dark-en", "voice", "dark", "en", 1080],
  ["voice-narrow-ko", "voice", "light", "ko", 375],
  ["typing-light-ko", "voice", "light", "ko", 1080],
  ["to-light-ko", "to", "light", "ko", 1080],
  ["to-narrow-dark-ko", "to", "dark", "ko", 375],
  ["choose-light-ko", "to", "light", "ko", 1080],
  ["choose-dark-en", "to", "dark", "en", 1080],
]) {
  const page = await browser.newPage({ viewport: { width, height: 620 }, deviceScaleFactor: 2, colorScheme: theme });
  page.on("pageerror", (error) => console.error(name, error.message));
  await page.goto(`http://127.0.0.1:1432/e2e/meeting-counterparts.html?scene=${scene}&theme=${theme}&lang=${lang}`);
  await page.getByText(lang === "ko" ? "가을 축제 준비 회의" : "Autumn fair planning").first().click();
  await page.locator(scene === "voice" ? ".voice-question" : ".meeting-todos").waitFor();
  if (name.startsWith("typing")) await page.getByRole("button", { name: "이름 적기" }).click();
  if (name.startsWith("choose")) await page.locator(".meeting-todo-meta button").first().click();
  if (await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)) console.error(name, "scrolls sideways");
  await page.screenshot({ path: resolve(out, `${name}.png`) });
  await page.close();
  console.log(name);
}
await browser.close();
