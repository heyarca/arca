import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Profile, settingsSections } from "../screens/Profile";
import { AppearanceProvider } from "../design/appearance";
import type { CloudProfile, DesktopData } from "../data/contract";
import type { LocalMeetings } from "../data/localMeetings";
import { useCloudProfile } from "../data/useCloudProfile";
import { useRelay } from "../data/useRelay";
import { useSignIn } from "../data/useSignIn";
import type { AccountIdentity } from "../data/contract";
import { catalogs } from "../strings/catalog";
import type { Language } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, identity, relayConnection, snapshot } from "./fixtures";
import { findSelectTrigger, pickOption, selectTrigger } from "./select";

const labels = catalogs.en;
type Section = "profile" | "settings";

// The screen runs on the native sign-in, relay and cloud-profile hooks; the
// harness mirrors the App shell wiring so these tests stay on the real data flow.
function RelayProfile({ data, signIn, identity, cloudProfile, initialSection, onOpenPeople }: {
  data: DesktopData; signIn: ReturnType<typeof useSignIn>; identity: AccountIdentity;
  cloudProfile: CloudProfile | null; initialSection?: Section; onOpenPeople?: () => void;
}) {
  const relay = useRelay(data, signIn, identity);
  return <Profile data={data} signIn={signIn} relay={relay} cloudProfile={cloudProfile} initialSection={initialSection} onOpenPeople={onOpenPeople} />;
}

function Harness({ data, initialSection, onOpenPeople }: { data: DesktopData; initialSection?: Section; onOpenPeople?: () => void }) {
  const signIn = useSignIn(data);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  const { profile: cloudProfile } = useCloudProfile(data, identity);
  return identity ? (
    <RelayProfile key={`${identity.userId}:${identity.organizationId}`} data={data} signIn={signIn} identity={identity}
      cloudProfile={cloudProfile} initialSection={initialSection} onOpenPeople={onOpenPeople} />
  ) : (
    <Profile data={data} signIn={signIn} relay={null} cloudProfile={cloudProfile} initialSection={initialSection} onOpenPeople={onOpenPeople} />
  );
}

function renderProfile({ data, initialSection, onOpenPeople }: { data?: DesktopData; initialSection?: Section; onOpenPeople?: () => void } = {}) {
  return render(
    <AppearanceProvider>
      <LanguageProvider>
        <Harness data={data ?? fixtureData()} initialSection={initialSection} onOpenPeople={onOpenPeople} />
      </LanguageProvider>
    </AppearanceProvider>,
  );
}

/** Every host capability the settings read: AI providers, chat alerts and local meeting notes. */
function fullData(overrides: Partial<DesktopData> = {}) {
  const localMeetings = { automatic: vi.fn(async () => true), setAutomatic: vi.fn(async (on: boolean) => on) } as unknown as LocalMeetings;
  return fixtureData({
    providerAction: vi.fn(async () => null),
    listChatProviders: async () => [{ id: "codex", driver: "codex", name: "Codex", available: true, authStatus: "authenticated", state: "ready", models: [], accessModes: [] }],
    chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: () => () => {}, onQuestionsChanged: () => () => {} },
    localMeetings,
    ...overrides,
  });
}

const nav = (lang: Language = "en") => within(screen.getByRole("tablist", { name: catalogs[lang]["settingsUi.sections"] }));
const pane = () => document.querySelector(".settings-pane") as HTMLElement;
const open = (label: string) => fireEvent.click(nav().getByRole("tab", { name: label }));

const allSections = ["settingsUi.account", "settingsUi.providers", "chatNotifications", "settingsUi.recording",
  "settingsUi.devices", "settingsUi.appearance", "settingsUi.about"] as const;

afterEach(() => localStorage.removeItem("appLanguage"));

describe("Settings sections", () => {
  it.each(["en", "ko"] as Language[])("lists every section in order with the host capabilities (%s)", async (lang) => {
    localStorage.setItem("appLanguage", lang);
    renderProfile({ data: fullData() });
    const names = nav(lang).getAllByRole("tab").map((button) => button.textContent);
    expect(names).toEqual(allSections.map((key) => catalogs[lang][key]));
  });

  it("leaves out sections the host has no source for", () => {
    expect(settingsSections(fixtureData())).toEqual(["account", "devices", "appearance", "about"]);
    expect(settingsSections(fullData())).toEqual(["account", "providers", "notifications", "recording", "devices", "appearance", "about"]);
  });

  it("opens on Account from the account row and on AI providers from ⌘,", () => {
    const first = renderProfile({ data: fullData() });
    expect(nav().getByRole("tab", { name: labels["settingsUi.account"] }).getAttribute("aria-selected")).toBe("true");
    first.unmount();
    renderProfile({ data: fullData(), initialSection: "settings" });
    expect(nav().getByRole("tab", { name: labels["settingsUi.providers"] }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("tabpanel", { name: labels["settingsUi.providers"] })).toBeTruthy();
  });

  it("reaches every setting from its section and shows no placeholder values", async () => {
    renderProfile({ data: fullData(), onOpenPeople: () => {} });
    expect(await within(pane()).findByRole("button", { name: labels.signIn })).toBeTruthy();
    expect(within(pane()).getByRole("button", { name: new RegExp(labels["profileUi.seeEveryone"]) })).toBeTruthy();
    const checks: [string, () => Promise<unknown>][] = [
      [labels["settingsUi.providers"], () => within(pane()).findByText("Codex")],
      [labels.chatNotifications, () => within(pane()).findByRole("switch", { name: labels.chatNotificationToggle })],
      [labels["settingsUi.recording"], async () => {
        const box = await within(pane()).findByRole("checkbox", { name: labels.meetingAuto });
        // The caption sits in the same block as its checkbox.
        expect(box.closest(".meeting-setting")?.textContent).toContain(labels.meetingPrivacy);
        return box;
      }],
      [labels["settingsUi.devices"], () => within(pane()).findByText(labels["profileUi.thisMac"])],
      [labels["settingsUi.appearance"], async () => {
        selectTrigger(labels["profileUi.appearance"], within(pane()));
        within(pane()).getByRole("radiogroup", { name: labels.chatColor });
        within(pane()).getByRole("radiogroup", { name: labels.characterColor });
        return findSelectTrigger(labels.language, within(pane()));
      }],
      [labels["settingsUi.about"], () => within(pane()).findByText(labels.fontLicenses)],
    ];
    for (const [section, check] of checks) {
      open(section);
      expect(await check()).toBeTruthy();
      expect(pane().textContent).not.toContain("—");
    }
    expect(document.querySelector(".settings-sheet")?.textContent).not.toMatch(/Level —|XP to level|Skills|Coats/);
  });

  it("imports T3 connections and remembers the exact subscription for meeting notes", async () => {
    let imported = false;
    let saved: Awaited<ReturnType<NonNullable<LocalMeetings["model"]>>> = null;
    const data = fullData({
      importT3Providers: async () => { imported = true; return { imported: ["home", "work", "metered"] }; },
      listChatProviders: async () => imported ? ["home", "work", "metered"].map(id => ({
        id, driver: "codex", name: id, available: true, authStatus: "authenticated", state: "ready",
        subscription: id !== "metered", accessModes: [],
        models: [{ id: "gpt-6.1-terra", name: "Terra", reasoningLevels: [], speedTiers: [] }],
      })) : [],
      localMeetings: {
        ...fullData().localMeetings!,
        model: async () => saved,
        setModel: async choice => { saved = choice; return choice; },
      },
    });
    const first = renderProfile({ data, initialSection: "settings" });
    fireEvent.click(await screen.findByRole("button", { name: labels.aiImportT3 }));
    await screen.findByText("work");
    open(labels["settingsUi.recording"]);
    await screen.findByRole("option", { name: "work: Terra (Subscription)" });
    const select = screen.getByRole("combobox") as HTMLSelectElement;
    expect(select.selectedOptions[0]?.textContent).toBe(labels.meetingModelDefault);
    expect(screen.queryByRole("option", { name: /^metered: Terra/ })).toBeNull();
    fireEvent.change(select, { target: { value: JSON.stringify(["work", "gpt-6.1-terra"]) } });
    expect(saved).toEqual({ provider: "work", model: "gpt-6.1-terra" });
    first.unmount();
    renderProfile({ data });
    open(labels["settingsUi.recording"]);
    await screen.findByRole("option", { name: "home: Terra (Subscription)" });
    expect((screen.getByRole("combobox") as HTMLSelectElement).selectedOptions[0]?.textContent).toBe("work: Terra (Subscription)");
  });

  it("keeps the native sign-in flow in Account", async () => {
    renderProfile();
    fireEvent.click(await screen.findByRole("button", { name: labels.signIn }));
    expect(await screen.findByText(labels.signInWaiting)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: labels.checkAgain }));
    expect(await screen.findByText(identity.email)).toBeTruthy();
    expect(screen.getByRole("button", { name: labels.signOut })).toBeTruthy();
  });

  it("opens Memory People from Account", () => {
    const onOpenPeople = vi.fn();
    renderProfile({ onOpenPeople });
    fireEvent.click(within(pane()).getByRole("button", { name: new RegExp(labels["profileUi.seeEveryone"]) }));
    expect(onOpenPeople).toHaveBeenCalledOnce();
  });

  it("puts the GitHub sync for the phone under Devices", async () => {
    renderProfile({ data: fixtureData({
      signInState: async () => snapshot({ status: "linked", identity }, { relayGeneration: 1 }),
      restoreRelay: async () => ({ generation: 1, value: relayConnection }),
    }) });
    await screen.findByText(identity.email);
    expect(screen.queryByText(labels.syncOn)).toBeNull();
    open(labels["settingsUi.devices"]);
    expect(await screen.findByText(labels.syncOn)).toBeTruthy();
    expect(screen.getByText(relayConnection.repository.fullName)).toBeTruthy();
  });

  it("offers the phone link under Devices before sign-in", async () => {
    renderProfile();
    open(labels["settingsUi.devices"]);
    expect(await within(pane()).findByRole("button", { name: labels.phoneOfferLink })).toBeTruthy();
  });

  it("changes the language and keeps the section", async () => {
    renderProfile();
    open(labels["settingsUi.appearance"]);
    pickOption(labels.language, labels.languageKorean, within(pane()));
    expect(document.documentElement.lang).toBe("ko");
    expect(await within(pane()).findByRole("heading", { name: catalogs.ko["settingsUi.appearance"] })).toBeTruthy();
    pickOption(catalogs.ko.language, catalogs.ko.languageEnglish, within(pane()));
    expect(document.documentElement.lang).toBe("en");
  });

  it("applies the appearance choice to the document", () => {
    renderProfile();
    open(labels["settingsUi.appearance"]);
    const appearance = labels["profileUi.appearance"];
    pickOption(appearance, labels["profileUi.appearanceLight"], within(pane()));
    expect(document.documentElement.dataset.appearance).toBe("light");
    pickOption(appearance, labels["profileUi.appearanceDark"], within(pane()));
    expect(document.documentElement.dataset.appearance).toBe("dark");
    pickOption(appearance, labels["profileUi.appearanceSystem"], within(pane()));
    expect(document.documentElement.dataset.appearance).toBeUndefined();
  });
});

describe("Account fed by the saved cloud profile", () => {
  const saved: CloudProfile = {
    displayName: "Jules Yeo", headline: "Founder", company: "Arca Labs",
    avatarUrl: "", companyUrl: null, sources: [],
  };

  it("names the My card from the saved profile", async () => {
    renderProfile({ data: fixtureData({
      signInState: async () => snapshot({ status: "linked", identity }),
      cloudProfile: async () => saved,
    }) });
    await screen.findByText("Founder");
    const inset = document.querySelector(".swift-profile-inset") as HTMLElement;
    expect(within(inset).getByText("Jules Yeo")).toBeTruthy();
    expect(within(inset).getByText("Arca Labs")).toBeTruthy();
    expect(document.querySelector(".swift-profile-avatar")?.textContent).toBe("J");
  });

  it("keeps the generic me-label when the cloud has no profile yet", async () => {
    renderProfile({ data: fixtureData({ signInState: async () => snapshot({ status: "linked", identity }) }) });
    await screen.findByText(identity.email);
    expect(within(document.querySelector(".swift-profile-inset") as HTMLElement).getByText(labels.me)).toBeTruthy();
    expect(screen.queryByText("Founder")).toBeNull();
  });
});
