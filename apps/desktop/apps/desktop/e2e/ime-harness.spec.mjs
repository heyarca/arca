import { $, $$, browser, expect } from "@wdio/globals";

it("logs one ASCII Enter submission in the packaged IME harness", async () => {
  const harness = $('[data-testid="arca-e2e-ime-harness"]');
  const editor = $('[data-testid="arca-e2e-ime-editor"] textarea');
  const payload = "synthetic ASCII draft";
  await browser.execute(() => { window.location.hash = "ime-harness"; });
  try {
    await expect(harness).toBeDisplayed();
    await editor.setValue(payload);
    await expect(editor).toHaveValue(payload);
    await browser.keys("Enter");
    const sends = $$('[data-testid="arca-e2e-ime-send"]');
    await expect(sends).toBeElementsArrayOfSize(1);
    const send = $('[data-testid="arca-e2e-ime-send"]');
    await expect(send.$("pre")).toHaveText(payload);
    await expect(send.$('[data-composing="false"]')).toBeDisplayed();
  } finally {
    await browser.execute(() => { window.location.hash = ""; });
    await expect(harness).not.toExist();
  }
});
