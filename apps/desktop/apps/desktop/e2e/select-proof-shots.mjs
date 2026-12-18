/* global console, URL */
// Before/after screenshots for the Select migration, from e2e/select-proof.tsx, at 2x in Chromium.
// Run with the dev server up: `vite --config e2e/memory-write.vite.config.ts`, then
// `node e2e/select-proof-shots.mjs <out>`. Each scene is shot closed, then with its target select
// pressed: the BoardUI Select opens its menu; a native <select> only takes focus, because headless
// Chromium does not draw a native select's menu into screenshots.
import { readFileSync } from "node:fs";
import { chromium } from "playwright";
const out = process.argv[2] ?? ".";
const base = "http://127.0.0.1:1432/e2e/select-proof.html";
const catalogs = { en: "en", ko: "ko" };
for (const lang in catalogs) catalogs[lang] = JSON.parse(readFileSync(new URL(`../src/strings/${lang}.json`, import.meta.url), "utf8"));
// The select each scene presses, by its label's catalog key.
const targets = { appearance: "profileUi.appearance", recording: "meetingModel", calendar: "calendarDraftCalendar", todo: "todoDueLabel" };
const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const browser = await chromium.launch();
for (const lang of ["en", "ko"]) {
  for (const theme of ["light", "dark"]) {
    for (const [scene, key] of Object.entries(targets)) {
      for (const state of ["closed", "pressed"]) {
        const page = await browser.newPage({ viewport: { width: 1280, height: 820 }, deviceScaleFactor: 2, colorScheme: theme });
        page.on("pageerror", (e) => console.error(scene, theme, lang, e.message));
        await page.goto(`${base}?scene=${scene}&theme=${theme}&lang=${lang}`);
        await page.waitForSelector("body[data-ready='1']", { timeout: 15000 });
        const label = catalogs[lang][key];
        // A BoardUI trigger is a button that opens a listbox, named "<value> <label>". A native select is a
        // combobox whose name starts with its label (a wrapping <label> adds the shown option after it).
        const control = page.getByRole("button", { name: new RegExp(`(^| )${escape(label)}$`) }).and(page.locator("[aria-haspopup='listbox']"))
          .or(page.getByRole("combobox", { name: new RegExp(`^${escape(label)}`) })).first();
        await control.scrollIntoViewIfNeeded();
        if (state === "pressed") {
          await control.click();
          if (await page.locator(".select-popover").count()) {
            await page.waitForSelector(".select-popover:not([data-entering])");
            await page.waitForTimeout(250);
          }
        }
        const file = `${scene}-${state}-${theme}-${lang}.png`;
        await page.screenshot({ path: `${out}/${file}` });
        await page.close();
        console.log(file);
      }
    }
  }
}
await browser.close();
