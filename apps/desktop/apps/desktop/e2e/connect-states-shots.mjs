/* global console, innerWidth, Event */
// Captures every state of the connection card (and the chat, Settings and sharing places that use
// it) in Chrome. Start the fixture server first, from apps/desktop/apps/desktop:
//   pnpm exec vite --config e2e/memory-write.vite.config.ts   (serves e2e/connect-states.html)
// Usage: node connect-states-shots.mjs <out-dir> <playwright-core path>
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const out = resolve(process.argv[2] ?? "shots");
const { chromium } = createRequire(import.meta.url)(process.argv[3] ?? "playwright-core");
mkdirSync(out, { recursive: true });
const URL = "http://127.0.0.1:1432/e2e/connect-states.html";
const WAIT_MS = 2 * 60_000;
const verdict = (app, more = {}) => ({ toolkit: app, state: "notConnected", otherAccounts: 0, canConnect: true, ...more });
// Chrome on this headless Mac drops out after a dozen pages, and quits with its last page, so every
// look gets a browser of its own, closed when the next one opens.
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

// Each state of one card, in both looks, at phone width.
const states = [
  ["checking", "SLACK", null, async () => {}],
  ["not-connected-calendar", "GOOGLECALENDAR", verdict("GOOGLECALENDAR", { mac: "notDetermined" }), async () => {}],
  ["mac-disconnected", "MACCALENDAR", verdict("MACCALENDAR"), async () => {}],
  ["mac-denied", "MACCALENDAR", verdict("MACCALENDAR", { mac: "denied" }), async () => {}],
  ["storage-error", "GMAIL", verdict("GMAIL", { state: "attention", reason: "storage" }), async () => {}],
  ["read-details", "GMAIL", verdict("GMAIL"), async page => { await page.locator("summary").click(); }],
  ["not-connected-slack", "SLACK", verdict("SLACK"), async () => {}],
  ["waiting-for-browser", "SLACK", verdict("SLACK"), async page => { await page.getByRole("button", { name: /Connect Slack|Slack 연결하기/ }).click(); await page.waitForSelector('[data-phase="waiting"]'); }],
  ["connected-gmail", "GMAIL", verdict("GMAIL", { state: "connected", account: "juniper@example.com" }), async () => {}],
  ["connected-calendar-via-mac", "MACCALENDAR", verdict("MACCALENDAR", { state: "connected", via: "mac", mac: "fullAccess" }), async () => {}],
  ["connected-slack-second-account", "SLACK", verdict("SLACK", { state: "connected", account: "Pilot team", otherAccounts: 1 }), async () => {}],
  ["needs-attention-expired", "SLACK", verdict("SLACK", { state: "attention", reason: "expired" }), async () => {}],
  ["needs-attention-refused", "GMAIL", verdict("GMAIL", { state: "attention", reason: "refused" }), async () => {}],
  ["failed-declined", "GMAIL", verdict("GMAIL", { state: "failed", reason: "declined" }), async () => {}],
  ["failed-offline", "SLACK", "throw", async () => {}],
  ["failed-signed-out", "SLACK", verdict("SLACK", { canConnect: false, reason: "signedOut" }), async () => {}],
  ["failed-calendar-denied-on-mac", "GOOGLECALENDAR", verdict("GOOGLECALENDAR", { mac: "denied" }), async () => {}],
  ["disconnect-confirm", "SLACK", verdict("SLACK", { state: "connected", account: "Pilot team" }), async page => { await page.getByRole("button", { name: /Disconnect Slack|연결 끊기 Slack/ }).click(); }],
  ["disconnected-link-stays", "SLACK", verdict("SLACK", { state: "connected", account: "Pilot team" }), async page => {
    await page.getByRole("button", { name: /Disconnect Slack|연결 끊기 Slack/ }).click();
    await page.getByRole("group").getByRole("button", { name: /Disconnect Slack|Slack 연결 끊기/ }).click();
    await page.waitForSelector("[data-phase='notConnected'] .connection-note >> text=/still in your|계정에 남아/");
  }],
];
const q = (value) => encodeURIComponent(JSON.stringify(value));
for (const [theme, lang] of looks) {
  for (const [name, app, v, act] of states) {
    const world = name === "checking" ? { [app]: "hang" } : v === null ? {} : { [app]: v };
    const page = await open(`${URL}?scene=card&app=${app}&theme=${theme}&lang=${lang}&world=${q(world)}`, { theme, width: 375, height: 420 });
    await page.waitForSelector(name === "checking" ? "[data-phase='checking']" : "[data-phase]:not([data-phase='checking'])");
    await act(page);
    await snap(`state-${name}-${theme}-${lang}-375`, page, ".connection", 375);
  }
}

// The chat: Arca asks for the calendar, the person signs in, the request goes on by itself.
for (const [theme, lang] of looks) {
  for (const width of [1050, 375]) {
    const page = await open(`${URL}?scene=chat&theme=${theme}&lang=${lang}`, { theme, width, height: width === 375 ? 900 : 720 });
    await page.waitForSelector(".connection[data-variant='chat']");
    await snap(`chat-1-asks-for-the-calendar-${theme}-${lang}-${width}`, page, null, width);
    await page.locator(".connection button.primary").first().click();
    await page.waitForSelector("[data-phase='waiting']");
    await snap(`chat-2-waiting-for-the-browser-${theme}-${lang}-${width}`, page, null, width);
    await page.evaluate(() => { window.__world.GOOGLECALENDAR = { toolkit: "GOOGLECALENDAR", state: "connected", account: "juniper@example.com", via: "google", otherAccounts: 0, canConnect: true }; });
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.waitForSelector("[data-phase='connected']");
    await page.waitForFunction(() => window.__sent.length === 1);
    await page.waitForTimeout(600);
    await snap(`chat-3-connected-and-the-request-went-on-${theme}-${lang}-${width}`, page, null, width);
  }
}

// The Mac source can finish with the keyboard. An older question must stay silent.
for (const [theme, lang] of looks) {
  for (const stale of [false, true]) {
    const page = await open(`${URL}?scene=chat&theme=${theme}&lang=${lang}&stale=${Number(stale)}`, { theme, width: 375, height: 990 });
    const button = page.locator(".connection button.primary").nth(1);
    await button.press("Enter");
    await page.waitForSelector("[data-phase='connected']");
    if (stale) await page.waitForSelector(".connection-resume button:disabled");
    else await page.waitForFunction(() => window.__sent.length === 1);
    await snap(`chat-mac-${stale ? "earlier" : "resumed"}-${theme}-${lang}-375`, page, null, 375);
    if (await page.evaluate(() => window.__sent.length) !== (stale ? 0 : 1)) throw new Error("Unexpected resume count");
  }
}

// Settings → Connections, and the sharing card.
for (const [theme, lang] of looks) {
  for (const width of [1050, 375]) {
    const world = {
      GMAIL: verdict("GMAIL", { state: "connected", account: "juniper@example.com", otherAccounts: 1 }),
      GOOGLECALENDAR: verdict("GOOGLECALENDAR", { mac: "notDetermined" }),
      SLACK: verdict("SLACK", { state: "attention", reason: "expired" }),
    };
    const page = await open(`${URL}?scene=settings&theme=${theme}&lang=${lang}&world=${q(world)}`, { theme, width, height: 760 });
    await page.waitForSelector(".thread-messages, .chat-welcome", { timeout: 15000 });
    await page.evaluate(() => window.__openConnections());
    await page.waitForSelector(".connections-page .connection:not([data-phase='checking'])");
    await page.waitForTimeout(300);
    await snap(`settings-connections-${theme}-${lang}-${width}`, page, null, width);
  }
  const share = await open(`${URL}?scene=share&theme=${theme}&lang=${lang}`, { theme, width: 560, height: 700 });
  await share.waitForSelector(".connection");
  await snap(`share-card-${theme}-${lang}-560`, share, null, 560);
  await share.evaluate(() => { window.__world.GMAIL = { toolkit: "GMAIL", state: "connected", account: "juniper@example.com", otherAccounts: 0, canConnect: true }; window.dispatchEvent(new Event("arca-connections")); });
  await share.waitForSelector("input[type=email]");
  await snap("share-recipients-" + theme + "-" + lang + "-560", share, null, 560);
}

// The page never finishes: two minutes pass on a fake clock.
for (const [theme, lang] of looks) {
  const page = await open(`${URL}?scene=card&app=SLACK&theme=${theme}&lang=${lang}`, { theme, width: 375, height: 420, clock: true });
  await page.waitForSelector("[data-phase='notConnected']");
  await page.locator(".connection button.primary").first().click();
  await page.waitForSelector("[data-phase='waiting']");
  await page.clock.fastForward(WAIT_MS + 4000);
  await page.waitForSelector("[data-phase='failed']");
  await snap(`state-failed-page-closed-${theme}-${lang}-375`, page, ".connection", 375);
}
await browser.close();
