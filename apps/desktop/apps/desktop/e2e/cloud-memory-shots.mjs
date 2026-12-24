// Start pnpm exec vite --config e2e/memory-write.vite.config.ts --port 1447 first.
// Usage: node e2e/cloud-memory-shots.mjs <out-dir> [playwright-core path]
import { strict as assert } from "node:assert";
import { mkdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { URL } from "node:url";
const { chromium } = createRequire(import.meta.url)(process.argv[3] ?? "playwright-core");
const out = process.argv[2];
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ channel: "chrome", headless: true });
try {
  for (const lang of ["ko", "en"]) for (const theme of ["light", "dark"]) {
    const page = await browser.newPage({ viewport: { width: 900, height: 780 }, deviceScaleFactor: 1,
      reducedMotion: "reduce", timezoneId: "Asia/Seoul", colorScheme: theme });
    page.setDefaultTimeout(6000);
    await page.route("**/*", route => route.request().url().startsWith("http://127.0.0.1:1447/") ? route.continue() : route.abort());
    const t = JSON.parse(readFileSync(new URL(`../src/strings/${lang}.json`, import.meta.url)));
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const go = async (scene, reason = "") => {
      await page.goto(`http://127.0.0.1:1447/e2e/cloud-memory.html?lang=${lang}&theme=${theme}&scene=${scene}&reason=${reason}`);
      if (scene !== "card" && scene !== "recording") {
        await page.getByRole("button", { name: t.account, exact: true }).click();
        await page.getByRole("tab", { name: t.settingsMemoryFolder, exact: true }).click();
      }
      assert.deepEqual(errors, []);
    };
    const button = key => page.getByRole("button", { name: t["cloudMemory." + key], exact: true });
    const shot = async name => {
      await page.evaluate(() => document.fonts.ready);
      assert.deepEqual(errors, []);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > 900), false);
      const png = await page.screenshot({ path: `${out}/${name}-${lang}-${theme}.png` });
      assert.ok(png.length < 1000000);
    };
    await go("off");
    await button("enable").waitFor();
    await shot("off");
    await go("on");
    await button("disable").waitFor();
    await shot("on");
    if (lang === "ko") {
      for (const [key, name] of [["disable", "question"], ["reads", "reads"], ["export", "export"]]) {
        await button(key).click();
        await page.locator("dialog[open]").waitFor();
        if (key === "reads") await page.getByRole("table").waitFor();
        await shot(name);
        await page.keyboard.press("Escape");
        await page.locator("dialog[open]").waitFor({ state: "detached" });
        assert.ok(await button(key).evaluate(el => el === document.activeElement));
      }
      for (const reason of ["otherMac", "full", "signedOut", "offline", "off"]) {
        await go("reason", reason);
        await page.getByText(t["cloudMemory." + (reason === "signedOut" ? "relink" : reason)], { exact: true }).waitFor();
        await shot("reason-" + reason);
        if (reason === "otherMac") {
          await button("takeover").click();
          await page.getByText(t["cloudMemory.moveHelp"]).waitFor();
          await shot("takeover");
        }
      }
      await go("guest");
      await page.getByText(t.phoneOfferLink).waitFor();
      await shot("guest");
      await go("erasing");
      await page.getByText(t["cloudMemory.erasing"]).waitFor();
      await shot("erasing");
      await go("card");
      await button("keep").waitFor();
      await page.getByText("박지우", { exact: true }).waitFor();
      await shot("card");
      await button("keep").click();
      await page.reload();
      await page.getByText(t.libraryUiWiki).waitFor();
      assert.equal(await button("keep").count(), 0);
      await go("recording");
      await page.locator(".swiftLib-rowTitle").first().click();
      await page.getByText(t.meetingOptions).click();
      const toggle = page.getByRole("switch", { name: t["cloudMemory.deviceOnly"] });
      await toggle.check();
      await page.locator(".meeting-options").evaluate(el => el.scrollIntoView({ block: "center" }));
      const help = await page.getByText(t["cloudMemory.deviceHelp"]).boundingBox();
      assert.ok(help && help.y + help.height < 780);
      await shot("recording");
    }
    await page.close();
  }
} finally { await browser.close(); }
