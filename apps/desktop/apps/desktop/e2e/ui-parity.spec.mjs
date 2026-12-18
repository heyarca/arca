import assert from "node:assert/strict";
import { log } from "node:console";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { $, $$, browser } from "@wdio/globals";

const output = process.env.ARCA_UI_SHOTS_DIR;

async function snapshot(name) {
  log(`UI-PROOF capture ${name}`);
  await browser.executeAsync((done) => { document.fonts.ready.then(() => { document.getAnimations().forEach((a) => a.pause()); done(); }); });
  if (output) { mkdirSync(output, { recursive: true }); await browser.saveScreenshot(join(output, `${name}.png`)); }
  const overflow = await browser.execute(() => ({ width: window.innerWidth, scroll: document.documentElement.scrollWidth }));
  assert.ok(overflow.scroll <= overflow.width + 1, `${name}: horizontal document overflow`);
}

it("keeps the Swift layout functional in both languages, appearances and window widths", async function () {
  this.timeout(120_000);
  await $(".swift-chat").waitForDisplayed();
  await browser.setWindowSize(1440, 900);
  await snapshot("native-signed-out-chat");
  for (const language of ["en", "ko"]) {
    for (const appearance of ["light", "dark"]) {
      await browser.execute((lang, theme) => {
        window.localStorage.setItem("appLanguage", lang);
        window.localStorage.setItem("arcaAppearance", theme);
        window.location.hash = "";
      }, language, appearance);
      await $('[data-fixture="arca-e2e-ui-fixture"]').waitForExist({ reverse: true });
      log(`UI-PROOF route ${language} ${appearance}`);
      await browser.execute(() => { window.location.hash = "#ui-fixture"; });
      await $('[data-fixture="arca-e2e-ui-fixture"] .chat-canvas').waitForDisplayed();
      await $(".thread-rows .thread-row").waitForDisplayed();
      await browser.setWindowSize(1440, 900);
      await snapshot(`${language}-${appearance}-chat-empty-wide`);
      await $(".thread-rows .thread-row").click();
      await $("article.swift-chat-thread").waitForDisplayed();
      await snapshot(`${language}-${appearance}-chat-thread-wide`);
      const nav = await $$(".primary-nav .nav-button");
      await nav[1].click();
      await $(".swiftLib").waitForDisplayed();
      await snapshot(`${language}-${appearance}-library-wide`);
      await $("button.swiftLib-row").waitForDisplayed();
      const meetings = await $$("button.swiftLib-row");
      assert.ok(meetings.length >= 2, "The synthetic library must contain both recordings");
      await meetings[0].click();
      await $(".swiftLib-noteBody").waitForDisplayed();
      const tabGeometry = await browser.execute(() => [...document.querySelectorAll('.swiftLib-tabs [role="tab"]')].map((tab) => {
        const rect = tab.getBoundingClientRect();
        return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
      }));
      assert.equal(tabGeometry.length, 2, "Both meeting tabs must exist");
      assert.ok(Math.abs(tabGeometry[0].y - tabGeometry[1].y) < 2, "Meeting tabs must share one horizontal row");
      assert.ok(tabGeometry[1].x >= tabGeometry[0].x + tabGeometry[0].width - 1, "Meeting tabs must not overlap");
      await snapshot(`${language}-${appearance}-meeting-wide`);
      // Actions moved into the quest panel beside the chat ("All tasks").
      await nav[0].click();
      await $(".quest-panel .text-button").click();
      await $(".actions-split").waitForDisplayed();
      await snapshot(`${language}-${appearance}-actions-wide`);
      // Profile and Settings open in the account sheet from the bottom-left account row.
      await $(".account-chip").click();
      await $(".account-sheet .swift-profile").waitForDisplayed();
      const maskSources = await browser.execute(() => [...document.querySelectorAll('.swift-profile-brand, .swift-profile-symbol-asset')].map((icon) => {
        const style = window.getComputedStyle(icon);
        return style.maskImage || style.webkitMaskImage;
      }));
      assert.equal(maskSources.length, 4, "All four Swift template assets must be rendered");
      assert.ok(maskSources.every((source) => source && source !== "none" && !source.includes("data:")), "Template masks must use emitted same-origin files");
      const loadedMasks = await browser.executeAsync((sources, done) => {
        Promise.all(sources.map((source) => new Promise((resolve) => {
          const image = new window.Image();
          image.onload = () => resolve(true);
          image.onerror = () => resolve(false);
          image.src = source.slice(4, -1).replace(/^"|"$/g, "");
        }))).then(done);
      }, maskSources);
      assert.ok(loadedMasks.every(Boolean), "The packaged CSP must permit the actual mask assets");
      await snapshot(`${language}-${appearance}-profile-wide`);
      await $(".account-sheet-close").click();
      for (const [index, name, selector] of [[2, "memory", ".memory-wiki"], [3, "insights", ".insights"], [4, "marketplace", ".insights"]]) {
        await nav[index].click();
        await $(selector).waitForDisplayed();
        await snapshot(`${language}-${appearance}-${name}-wide`);
      }
      await $(".account-chip").click();
      await $(".account-sheet .swift-profile").waitForDisplayed();
      await browser.setWindowSize(900, 700);
      await snapshot(`${language}-${appearance}-profile-compact`);
      await $(".account-sheet-close").click();
      await nav[0].click();
      await $(".chat-canvas").waitForDisplayed();
      await snapshot(`${language}-${appearance}-chat-compact`);
    }
  }
});
