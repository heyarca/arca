/* global console, getComputedStyle */
// Captures the recordings-split fixture in Chrome (light + dark): the divider mid-drag, a note
// with its diagram, the PDF chip and the PDF preview. Start the fixture server first:
//   npx vite --config e2e/polish-1204.vite.config.ts   (serves e2e/recordings-split.html)
// Usage: node e2e/recordings-split-shots.mjs <out-dir> [playwright-core path]
import { mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const out = resolve(process.argv[2] ?? "shots");
const require = createRequire(import.meta.url);
const { chromium } = require(process.argv[3] ?? "playwright-core");
mkdirSync(out, { recursive: true });
const base = "http://127.0.0.1:1431/e2e/recordings-split.html";
const browser = await chromium.launch({ channel: "chrome", headless: true });
// A separate page prints the PDF with Chromium's printToPDF, the same renderer Electron uses.
const printer = await browser.newPage();
const report = {};
for (const theme of (process.env.THEMES ?? "light,dark").split(",")) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, colorScheme: theme });
  const page = await context.newPage();
  await page.exposeFunction("arcaPrintPdf", async (html) => {
    await printer.setContent(html, { waitUntil: "load" });
    const pdf = await printer.pdf({ format: "A4", printBackground: true, preferCSSPageSize: true });
    writeFileSync(resolve(out, `meeting-${theme}.pdf`), pdf);
    const pages = (pdf.toString("latin1").match(/\/Type\s*\/Page(?![a-zA-Z])/g) ?? []).length;
    return { base64: pdf.toString("base64"), pages, bytes: pdf.length };
  });
  await page.goto(`${base}?theme=${theme}`);
  await page.getByRole("heading", { name: "Actions before Friday" }).waitFor();
  await page.getByRole("group", { name: "Who owes what" }).waitFor();
  await page.getByRole("button", { name: /^Open .*\.pdf$/ }).waitFor();
  await page.waitForFunction(() => !document.querySelector(".meeting-pdf-chip[aria-busy]"));
  // Colors actually painted: note text, table header and cell against the card.
  report[theme] = await page.evaluate(() => {
    const color = (sel, prop = "color") => { const el = document.querySelector(sel); return el ? getComputedStyle(el)[prop] : null; };
    const opacity = (sel) => { let el = document.querySelector(sel), o = 1; while (el) { o *= Number(getComputedStyle(el).opacity); el = el.parentElement; } return o; };
    return {
      heading: color(".arca-markdown h2"), paragraph: color(".swiftLib-card .arca-markdown p"),
      cell: color(".arca-markdown td"), header: color(".arca-markdown-table thead", "backgroundColor"),
      card: color(".swiftLib-card", "backgroundColor"), cellOpacity: opacity(".arca-markdown td"),
      listWidth: Math.round(document.querySelector(".swiftLib-list").getBoundingClientRect().width),
    };
  });
  // Mid-drag on the divider.
  const handle = page.getByRole("separator", { name: "Resize list" });
  const box = await handle.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + 300);
  await page.mouse.down();
  await page.mouse.move(box.x + 120, box.y + 300, { steps: 6 });
  await page.screenshot({ path: resolve(out, `split-mid-drag-${theme}.png`) });
  report[theme].dragged = Math.round(await page.evaluate(() => document.querySelector(".swiftLib-list").getBoundingClientRect().width));
  await page.mouse.up();
  await page.locator(".meeting-diagram-card").scrollIntoViewIfNeeded();
  await page.locator(".swiftLib-detail").screenshot({ path: resolve(out, `note-diagram-${theme}.png`) });
  await page.locator(".meeting-share").scrollIntoViewIfNeeded();
  await page.locator(".meeting-share").screenshot({ path: resolve(out, `pdf-chip-${theme}.png`) });
  await page.getByRole("button", { name: /^Open .*\.pdf$/ }).click();
  await page.getByRole("dialog").waitFor();
  await page.waitForTimeout(1200);
  await page.screenshot({ path: resolve(out, `pdf-preview-${theme}.png`) });
  await page.keyboard.press("Escape");
  // Same width on the Wiki tab.
  await page.getByRole("button", { name: "Wiki" }).click();
  await page.waitForTimeout(300);
  report[theme].wikiWidth = Math.round(await page.evaluate(() => document.querySelector(".swiftLib-list").getBoundingClientRect().width));
  await page.screenshot({ path: resolve(out, `wiki-same-split-${theme}.png`) });
  await context.close();
}
await browser.close();
writeFileSync(resolve(out, `report-${Object.keys(report).join("-")}.json`), JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 2));
