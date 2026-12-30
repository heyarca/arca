/* global console, innerWidth */
// Run against the local synthetic calendar fixture.
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const out = resolve(process.argv[2] ?? "shots");
const { chromium } = createRequire(import.meta.url)(process.argv[3] ?? "playwright-core");
mkdirSync(out, { recursive: true });
const URL = "http://127.0.0.1:1432/e2e/connect-states.html";
const looks = [["light", "en"], ["dark", "ko"]];
let browser = null;

async function open(url, { theme, width, height = 700, clock = false }) {
  await browser?.close();
  browser = await chromium.launch({ channel: "chrome", headless: true });
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 2, colorScheme: theme });
  page.on("pageerror", error => console.error("pageerror", error.message));
  if (clock) await page.clock.install();
  await page.goto(url);
  return page;
}
const sideways = async (name, page, width) => { if (await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)) console.error(name, "scrolls sideways at", width); };
async function snap(name, page, target, width) {
  // The chat card fades in over 0.28 s; wait it out so no shot catches it half drawn.
  await page.waitForTimeout(500);
  await sideways(name, page, width);
  await (target ? page.locator(target).first() : page).screenshot({ path: resolve(out, name + ".png") });
  console.log(name);
}


try {
  for (const [theme, lang] of looks) {
    const width = 1100;
    const url = URL + "?scene=chat&lang=" + lang + "&theme=" + theme;
    const page = await open(url, { theme, width });
    const card = page.locator(".connection");
    await card.locator("button.primary:enabled").waitFor();
    await snap("chat-" + lang, page, null, width);
    await card.locator("summary").click();
    await snap("details-" + lang, page, ".connection", width);
    await card.locator("button.primary").click();
    await page.waitForFunction(() => window.__opened.length === 1);
    await snap("waiting-" + lang, page, ".connection", width);
    await page.evaluate(() => { window.__world.GOOGLECALENDAR = { reason: "refused" }; });
    await card.locator("button.primary:enabled").waitFor();
    await snap("refused-" + lang, page, ".connection", width);
    await card.locator(".connection-mac button").click();
    await page.waitForFunction(() => window.__sent.length === 1);
    await snap("resumed-" + lang, page, null, width);
    const settings = await open(url, { theme, width });
    await settings.locator(".connection button.primary:enabled").waitFor();
    await settings.evaluate(() => {
      window.__world = { GOOGLECALENDAR: { state: "on", choice: { id: "one", generation: "1", name: "alex@example.com" } }, MACCALENDAR: { state: "unchecked" } };
      window.__openConnections();
    });
    const rows = settings.locator(".connections-page");
    await rows.getByText("alex@example.com").waitFor();
    if (await settings.locator(".settings-pane h2").count() !== 1) throw new Error("Expected one settings heading");
    await snap("settings-" + lang, settings, null, width);
    await rows.locator("section").first().locator(".text-button").click();
    await snap("confirm-" + lang, settings, ".connections-page", width);
    await rows.locator(".danger").click();
    await rows.locator('[data-phase="off"]').waitFor();
    await snap("off-" + lang, settings, ".connections-page", width);
  }
} finally { await browser?.close(); }
