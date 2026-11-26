import { $, browser, expect } from "@wdio/globals";

it("opens the Arca window and renders the application root", async () => {
  await expect($("#root")).toBeDisplayed();
  const title = await browser.execute(() => window.__TAURI__.window.getCurrentWindow().title());
  expect(title).toBe("Arca");
});
