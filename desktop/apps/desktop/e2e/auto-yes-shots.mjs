import { URL } from "node:url";
import { chromium } from "playwright";
import { readFileSync } from "node:fs";
import { strict as assert } from "node:assert";
// Run the Vite fixture with e2e/memory-write.vite.config.ts on port 1439 first.
const browser = await chromium.launch();
try {
  for (const [lang, theme] of [["en", "light"], ["ko", "dark"]]) {
    const t = JSON.parse(readFileSync(new URL(`../src/strings/${lang}.json`, import.meta.url)));
    const page = await browser.newPage({ viewport: { width: 940, height: 925 }, deviceScaleFactor: 2, reducedMotion: "reduce", timezoneId: "Asia/Seoul" });
    const go = scene => page.goto(`http://127.0.0.1:1439/e2e/auto-yes.html?page=${scene}&lang=${lang}&theme=${theme}`);
    const press = (key, n) => page.getByRole("button", {name: t[key].replace("{n}", n), exact: true}).click({ timeout: 6000 });
    const shot = async scene => {
      await page.evaluate(() => document.fonts.ready);
      await page.locator(".settings-pane").evaluate(p => { p.scrollTop = 0; });
      await page.screenshot({ path: `${process.argv[2]}/${scene}-${lang}.png` });
    };
    await go("auto");
    await press("autoYes.selectAll");
    assert.equal(await page.getByRole("checkbox", {checked: true}).count(), 5);
    await shot("select");
    await press("autoYes.review",5);
    await shot("review");
    await press("autoYes.enable",5);
    await press("autoYes.pause");
    await page.getByText(t["autoYes.paused"], {exact:true}).first().waitFor();
    await shot("paused");
    await go("mail");
    await press("gmailMemory.preview");
    await page.getByRole("checkbox").first().check();
    await shot("gmail");
    await page.close();
  }
} finally { await browser.close(); }
