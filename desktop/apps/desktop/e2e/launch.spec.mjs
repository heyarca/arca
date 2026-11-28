import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { URL, fileURLToPath } from "node:url";
import { $, browser, expect } from "@wdio/globals";

it("opens the Arca window and renders the application root", async () => {
  await expect($("#root")).toBeDisplayed();
  const title = await browser.execute(() => window.__TAURI__.window.getCurrentWindow().title());
  expect(title).toBe("Arca");
});

it("exits a duplicate launch without involving the running process", async () => {
  const portProbe = createServer();
  portProbe.listen(0, "127.0.0.1");
  await once(portProbe, "listening");
  const { port } = portProbe.address();
  portProbe.close();
  await once(portProbe, "close");

  const executable = fileURLToPath(new URL(
    "../../../target/e2e/release/bundle/macos/Arca.app/Contents/MacOS/arca-desktop", import.meta.url,
  ));
  const handles = await browser.getWindowHandles();
  const duplicate = spawnSync(executable, [], {
    encoding: "utf8", timeout: 5_000,
    env: { ...process.env, TAURI_WEBDRIVER_PORT: String(port) },
  });
  if (duplicate.error) throw duplicate.error;
  assert.equal(duplicate.status, 0, duplicate.stderr);
  assert.match(duplicate.stderr, /Arca is already running for this profile\.|Arca가 이 프로필에서 이미 실행 중입니다\./);
  assert.deepEqual(await browser.getWindowHandles(), handles);
  await expect($("#root")).toBeDisplayed();
});
