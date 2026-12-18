import { isInaccessible, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { ProviderSetup } from "../components/ProviderSetup";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";

it.each(["en", "ko"] as const)("explains the custom Claude server in Settings (%s)", async lang => {
  localStorage.setItem("appLanguage", lang);
  try {
    const data = fixtureData({ listChatProviders: async () => [true, false].map(customClaudeServer => ({
      id: String(customClaudeServer), driver: "claudeAgent", name: customClaudeServer ? "Custom" : "Direct",
      available: true, authStatus: "authenticated", state: "ready", models: [], accessModes: [], customClaudeServer,
    })) });
    render(<LanguageProvider><ProviderSetup data={data} /></LanguageProvider>);
    const [custom, direct] = await screen.findAllByRole("listitem");
    expect(isInaccessible(within(custom!).getByText(catalogs[lang].aiClaudeCustomServer))).toBe(false);
    expect(within(direct!).queryByText(catalogs[lang].aiClaudeCustomServer)).toBeNull();
  } finally {
    localStorage.removeItem("appLanguage");
  }
});
