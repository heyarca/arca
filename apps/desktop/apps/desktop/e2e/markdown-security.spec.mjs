import assert from "node:assert/strict";
import { info } from "node:console";
import { readFileSync, readdirSync } from "node:fs";
import { createServer } from "node:http";
import { once } from "node:events";
import { URL } from "node:url";
import { $, $$, browser, expect } from "@wdio/globals";
import { assertCsp, assertPackagedPolicy, assertReleasePolicy } from "../../../scripts/security-policy.mjs";

const inputDir = new URL("../../../fixtures/markdown/inputs/", import.meta.url);
const fixtures = readdirSync(inputDir).filter((name) => /^adv-.*\.md$/.test(name)).sort();
const fixtureSelector = "#markdown-security-fixture";
const cspDocument = () => browser.execute(() => window.arcaMarkdownAudit.evidence());

it("audits the packaged CSP, main authority, native navigation, and Markdown actions", async () => {
  const requests = [];
  const server = createServer((request, response) => {
    requests.push(request.url);
    response.writeHead(204).end();
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  try {
    const sink = `http://127.0.0.1:${server.address().port}`;
    const approved = `${sink}/approved`;
    const code = "echo safe  ";
    const origin = await browser.getUrl();
    const handles = await browser.getWindowHandles();
    const before = await cspDocument();
    assertPackagedPolicy(before);

    const app = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app;
    const main = JSON.parse(readFileSync(new URL("../src-tauri/capabilities/main.json", import.meta.url), "utf8"));
    assertReleasePolicy(app, [main]);
    assert.throws(() => assertReleasePolicy(app, [{ ...main, permissions: [...main.permissions, "clipboard-manager:allow-read-text"] }]), /Unexpected release permissions/);
    assert.throws(() => assertCsp(before.cspHeaders[0].replace("img-src 'self'", `img-src 'self' ${sink}`), true), /CSP img-src/);
    assert.throws(() => assertPackagedPolicy({ ...before, allowedCommands: [...before.allowedCommands, "plugin:opener|open_url"] }), /Unexpected runtime command/);

    assert.ok(fixtures.length > 0, "Missing adversarial Markdown corpus");
    const corpus = fixtures.map((name) => readFileSync(new URL(name, inputDir), "utf8")
      .replaceAll("https://example.test", sink).replaceAll("//example.test", `//127.0.0.1:${server.address().port}`));
    corpus.push(`[approved](${approved})\n\n![image](${sink}/image.png)\n\n\`\`\`sh\n${code}\n\`\`\`\n`);
    await browser.execute((source) => window.arcaMarkdownAudit.mount(source), corpus.join("\n\n---\n\n"));
    const fixture = $(fixtureSelector);
    await expect(fixture).toBeDisplayed();
    assert.equal(await browser.execute((selector) => document.querySelector(selector).querySelectorAll("script,img,iframe,a[href]").length, fixtureSelector), 0);
    assert.match(await fixture.getText(), /<script>void 0<\/script>/);
    const afterRender = await cspDocument();
    for (const key of ["invokes", "opened", "copied", "blockedNavigations", "blockedNewWindows"]) {
      assert.deepEqual(afterRender[key], before[key], `Rendering triggered ${key}`);
    }

    await browser.execute((selector) => {
      const link = [...document.querySelector(selector).querySelectorAll('[role="link"]')].find((node) => node.textContent === "approved");
      for (const [type, options] of [
        ["click", { metaKey: true }], ["click", { ctrlKey: true }], ["auxclick", { button: 1 }],
        ["contextmenu", { button: 2 }],
      ]) {
        link.dispatchEvent(new MouseEvent(type, { ...options, bubbles: true, cancelable: true }));
      }
    }, fixtureSelector);
    const afterModifiers = await cspDocument();
    assert.deepEqual(afterModifiers.opened, before.opened);
    assert.deepEqual(afterModifiers.invokes, before.invokes);
    await expect(browser).toHaveUrl(origin);
    assert.deepEqual(await browser.getWindowHandles(), handles);
    assert.deepEqual(requests, []);

    const rejected = ["javascript:alert", "data:text/plain,hello", "file:///tmp/noop", `${sink}/%0d`, "//127.0.0.1/relative"];
    const rejectedKinds = await browser.execute(async (urls) => {
      const results = [];
      for (const url of urls) {
        try { await window.__TAURI__.core.invoke("open_external_link", { url }); results.push("accepted"); }
        catch (error) { results.push(error.kind); }
      }
      return results;
    }, rejected);
    assert.deepEqual(rejectedKinds, rejected.map(() => "invalidLink"));
    assert.deepEqual((await cspDocument()).opened, before.opened);

    const approvedLink = $(`${fixtureSelector} [role="link"][data-audit-approved]`);
    await browser.execute((selector) => {
      [...document.querySelector(selector).querySelectorAll('[role="link"]')]
        .find((node) => node.textContent === "approved").setAttribute("data-audit-approved", "");
    }, fixtureSelector);
    await approvedLink.click();
    await browser.waitUntil(async () => (await cspDocument()).opened.length > before.opened.length);
    assert.deepEqual((await cspDocument()).opened.slice(before.opened.length), [approved]);
    const copyButtons = await $$(`${fixtureSelector} .arca-markdown-code button`);
    await copyButtons.at(-1).click();
    await browser.waitUntil(async () => (await cspDocument()).copied.length > before.copied.length);
    assert.deepEqual((await cspDocument()).copied.slice(before.copied.length), [code]);

    const localPopup = new URL("/index.html?native-new-window", origin).href;
    const localScriptedPopup = new URL("/index.html?native-window-open", origin).href;
    await browser.execute((base, popupUrl, scriptedUrl) => {
      const navigation = document.createElement("a");
      navigation.id = "native-nav-probe";
      navigation.href = `${base}/native-navigation`;
      navigation.textContent = "Navigation probe";
      const popup = document.createElement("a");
      popup.id = "native-window-probe";
      popup.href = popupUrl;
      popup.target = "_blank";
      popup.textContent = "New-window probe";
      const scripted = document.createElement("button");
      scripted.id = "native-window-open-probe";
      scripted.textContent = "Scripted new-window probe";
      scripted.onclick = () => {
        scripted.dataset.blocked = String(window.open(scriptedUrl) === null);
      };
      document.body.prepend(navigation, popup, scripted);
    }, sink, localPopup, localScriptedPopup);
    await $("#native-nav-probe").click();
    await browser.waitUntil(async () => (await cspDocument()).blockedNavigations.includes(`${sink}/native-navigation`));
    await $("#native-window-probe").click();
    await expect(browser).toHaveUrl(origin);
    assert.deepEqual(await browser.getWindowHandles(), handles, "A target=_blank link created a window");
    const scriptedProbe = $("#native-window-open-probe");
    await scriptedProbe.click();
    await expect(scriptedProbe).toHaveAttribute("data-blocked", "true");
    await expect(browser).toHaveUrl(origin);
    assert.deepEqual(await browser.getWindowHandles(), handles, "window.open created a window");
    const blocked = (await cspDocument()).blockedNewWindows;
    info(`WKWebView popup probes: target=_blank ${blocked.includes(localPopup) ? "denied by native callback" : "blocked before native callback"}; window.open ${blocked.includes(localScriptedPopup) ? "denied by native callback" : "blocked before native callback"}.`);
    assert.deepEqual((await cspDocument()).opened.slice(before.opened.length), [approved]);
    assert.deepEqual((await cspDocument()).copied.slice(before.copied.length), [code]);
    assert.deepEqual(requests, []);
  } finally {
    server.close();
    await once(server, "close");
  }
});
