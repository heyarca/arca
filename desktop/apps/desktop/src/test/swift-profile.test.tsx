import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Profile } from "../screens/Profile";
import { AppearanceProvider } from "../design/appearance";
import type { CloudProfile, DesktopData } from "../data/contract";
import { useCloudProfile } from "../data/useCloudProfile";
import { useRelay } from "../data/useRelay";
import { useSignIn } from "../data/useSignIn";
import type { AccountIdentity } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, identity, relayConnection, snapshot } from "./fixtures";

const labels = catalogs.en;
const UNKNOWN = "—";
type Section = "profile" | "settings";

// The screen runs on the native sign-in, relay and cloud-profile hooks; the
// harness mirrors the App shell wiring so these tests stay on the real data flow.
function RelayProfile({ data, signIn, identity, cloudProfile, initialSection }: {
  data: DesktopData;
  signIn: ReturnType<typeof useSignIn>;
  identity: AccountIdentity;
  cloudProfile: CloudProfile | null;
  initialSection?: Section;
}) {
  const relay = useRelay(data, signIn, identity);
  return <Profile signIn={signIn} relay={relay} cloudProfile={cloudProfile} initialSection={initialSection} />;
}

function Harness({ data, initialSection }: { data: DesktopData; initialSection?: Section }) {
  const signIn = useSignIn(data);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  const cloudProfile = useCloudProfile(data, identity);
  return identity ? (
    <RelayProfile key={`${identity.userId}:${identity.organizationId}`}
      data={data} signIn={signIn} identity={identity} cloudProfile={cloudProfile} initialSection={initialSection} />
  ) : (
    <Profile signIn={signIn} relay={null} cloudProfile={cloudProfile} initialSection={initialSection} />
  );
}

function renderProfile({ data, initialSection }: { data?: DesktopData; initialSection?: Section } = {}) {
  return render(
    <AppearanceProvider>
      <LanguageProvider>
        <Harness data={data ?? fixtureData()} initialSection={initialSection} />
      </LanguageProvider>
    </AppearanceProvider>,
  );
}

function rowButton(name: string) {
  return screen.findByRole<HTMLButtonElement>("button", { name: (accessible) => accessible.startsWith(name) });
}

function row(name: string) {
  return screen.findByRole<HTMLButtonElement>("button", { name: (accessible) => accessible.includes(name) });
}

const boardTitles = [
  "profileUi.myCard", "settings", "product", "profileUi.connectedApps",
  "profileUi.peopleYouMet", "profileUi.memory", "profileUi.condition", "profileUi.devices",
] as const;

describe("Swift profile board", () => {
  it("renders the source card order and the centered identity header", async () => {
    renderProfile();
    await screen.findByText(labels["profileUi.myCard"]);
    const board = document.querySelector(".swift-profile-board");
    const titles = Array.from(board?.querySelectorAll("h2") ?? []).map((h2) => h2.textContent);
    expect(titles).toEqual(boardTitles.map((key) => labels[key]));
    const header = document.querySelector(".swift-profile-header");
    expect(within(header as HTMLElement).getByText(labels.me)).toBeTruthy();
    expect(document.querySelector(".swift-profile-avatar")?.textContent).toBe("M");
  });

  it("shows the Edit capsule visibly disabled with an unavailable reason", async () => {
    renderProfile();
    const edit = await screen.findByRole<HTMLButtonElement>("button", { name: labels["profileUi.edit"] });
    expect(edit.disabled).toBe(true);
    expect(edit.title).toBe(labels["profileUi.unavailable"]);
  });

  it("keeps the native sign-in flow inside the My card", async () => {
    renderProfile();
    fireEvent.click(await screen.findByRole("button", { name: labels.signIn }));
    expect(await screen.findByText(labels.signInWaiting)).toBeTruthy();
    fireEvent.click(await rowButton(labels.checkAgain));
    expect(await screen.findByText(identity.email)).toBeTruthy();
    expect(screen.getByRole("button", { name: labels.signOut })).toBeTruthy();
  });

  it("keeps unwired settings rows in source anatomy with unknown values", async () => {
    renderProfile();
    for (const key of ["profileUi.notchArca", "profileUi.floatingArca", "profileUi.autonomy", "profileUi.storage"] as const) {
      const disabled = await rowButton(labels[key]);
      expect(disabled.disabled).toBe(true);
      expect(disabled.title).toBe(labels["profileUi.unavailable"]);
      expect(disabled.textContent).toContain(UNKNOWN);
    }
    const language = await rowButton(labels.language);
    expect(language.disabled).toBe(false);
  });

  it("renders the Arca growth anatomy with unknown level values", async () => {
    renderProfile();
    const growth = screen.getByText(labels.product).closest("section");
    expect(growth?.querySelector(".arca-pet")).toBeTruthy();
    expect(growth?.querySelector(".swift-profile-progress")).toBeTruthy();
    expect(screen.getByText("Level —")).toBeTruthy();
    expect(screen.getByText("— / — XP to level —")).toBeTruthy();
    for (const key of ["profileUi.skills", "profileUi.coats"] as const) {
      const growthRow = await rowButton(labels[key]);
      expect(growthRow.disabled).toBe(true);
      expect(growthRow.textContent).toContain(UNKNOWN);
    }
  });

  it("lists the three connectors with disabled Connect controls and no connected claims", async () => {
    renderProfile();
    for (const key of ["profileUi.gmail", "profileUi.googleCalendar", "profileUi.slack"] as const) {
      const connector = await row(labels[key]);
      expect(connector.disabled).toBe(true);
      expect(connector.textContent).toContain(labels["profileUi.connect"]);
      expect(connector.textContent).not.toContain("Connected");
    }
    const brands = document.querySelectorAll(".swift-profile-brand");
    expect(brands.length).toBe(2);
    for (const brand of brands) {
      expect(brand.getAttribute("aria-hidden")).toBe("true");
    }
    const slack = document.querySelector(".swift-profile-brand-glyph");
    expect(slack?.textContent).toBe("#");
  });

  it("keeps People, Memory and Condition pills with unknown metrics", async () => {
    renderProfile();
    const board = document.querySelector(".swift-profile-board");
    const pills = Array.from(board?.querySelectorAll(".swift-profile-pill") ?? []) as HTMLButtonElement[];
    expect(pills.length).toBe(3);
    for (const pill of pills) expect(pill.disabled).toBe(true);
    expect(within(pills[0] as HTMLElement).getByText(labels["profileUi.seeEveryone"])).toBeTruthy();
    expect(pills[1]?.textContent).toBe("— memories · Open the graph");
    expect(pills[2]?.textContent).toBe("Readiness — · See today");
  });

  it("shows only the This Mac device row without invented peers or presence", async () => {
    renderProfile();
    const devices = screen.getByText(labels["profileUi.devices"]).closest("section");
    expect(devices?.textContent).toContain(labels["profileUi.thisMac"]);
    const rows = devices?.querySelectorAll(".swift-profile-device");
    expect(rows?.length).toBe(1);
    expect(devices?.querySelector(".swift-profile-device")?.textContent).toContain(UNKNOWN);
    const board = document.querySelector(".swift-profile-board");
    expect(board?.textContent).not.toMatch(/\d/);
    expect(board?.textContent).not.toMatch(/XP \d|Level \d|Readiness \d/);
  });

  it("moves the GitHub attach flow into the settings detail", async () => {
    renderProfile({ data: fixtureData({
      signInState: async () => snapshot({ status: "linked", identity }, { relayGeneration: 1 }),
      restoreRelay: async () => ({ generation: 1, value: relayConnection }),
    }) });
    await screen.findByText(identity.email);
    expect(screen.queryByText(labels.syncOn)).toBeNull();
    fireEvent.click(await rowButton(labels["profileUi.allSettings"]));
    expect(await screen.findByText(labels.syncOn)).toBeTruthy();
    expect(screen.getByText(relayConnection.repository.fullName)).toBeTruthy();
  });
});

describe("Settings detail", () => {
  it("opens from the language row and the key badge, then goes back", async () => {
    renderProfile();
    fireEvent.click(await rowButton(labels.language));
    expect(await screen.findByRole("button", { name: labels.back })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: labels.back }));
    fireEvent.click(await screen.findByRole("button", { name: labels["profileUi.allSettings"] }));
    expect(await screen.findByRole("button", { name: labels.back })).toBeTruthy();
  });

  it("opens directly when the shell asks for the settings section", async () => {
    renderProfile({ initialSection: "settings" });
    expect(await screen.findByRole("button", { name: labels.back })).toBeTruthy();
    expect(screen.getByRole("heading", { name: labels.settings })).toBeTruthy();
  });

  it("changes the language and keeps it for the board", async () => {
    renderProfile({ initialSection: "settings" });
    const select = await screen.findByLabelText(labels.language) as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "ko" } });
    expect(document.documentElement.lang).toBe("ko");
    expect(await screen.findByLabelText(catalogs.ko.language)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: catalogs.ko.back }));
    expect(await screen.findByRole("button", { name: catalogs.ko["profileUi.allSettings"] })).toBeTruthy();
    expect(screen.getByText(catalogs.ko.languageKorean)).toBeTruthy();
  });

  it("applies the appearance choice to the document", async () => {
    renderProfile({ initialSection: "settings" });
    const select = await screen.findByLabelText(labels["profileUi.appearance"]) as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "light" } });
    expect(document.documentElement.dataset.appearance).toBe("light");
    fireEvent.change(select, { target: { value: "dark" } });
    expect(document.documentElement.dataset.appearance).toBe("dark");
    fireEvent.change(select, { target: { value: "system" } });
    expect(document.documentElement.dataset.appearance).toBeUndefined();
  });
});

describe("Profile cards fed by the saved cloud profile", () => {
  const saved: CloudProfile = {
    displayName: "Jules Yeo", headline: "Founder", company: "Arca Labs",
    avatarUrl: "", companyUrl: null, sources: [],
  };

  it("names the board and the My card from the saved profile", async () => {
    renderProfile({ data: fixtureData({
      signInState: async () => snapshot({ status: "linked", identity }),
      cloudProfile: async () => saved,
    }) });
    // The saved name replaces the generic me-label once the profile arrives.
    await screen.findByText("Founder");
    // The centered identity header uses the saved display name and its initial.
    const header = document.querySelector(".swift-profile-header");
    expect(within(header as HTMLElement).getByText("Jules Yeo")).toBeTruthy();
    expect(document.querySelector(".swift-profile-avatar")?.textContent).toBe("J");
    // The My card inset carries the saved name and the headline/company fields.
    const inset = document.querySelector(".swift-profile-inset");
    expect(within(inset as HTMLElement).getByText("Jules Yeo")).toBeTruthy();
    expect(within(inset as HTMLElement).getByText("Founder")).toBeTruthy();
    expect(within(inset as HTMLElement).getByText("Arca Labs")).toBeTruthy();
  });

  it("keeps the generic me-label when the cloud has no profile yet", async () => {
    renderProfile({ data: fixtureData({
      signInState: async () => snapshot({ status: "linked", identity }),
    }) });
    await screen.findByText(labels["profileUi.myCard"]);
    const header = document.querySelector(".swift-profile-header");
    expect(within(header as HTMLElement).getByText(labels.me)).toBeTruthy();
    expect(screen.queryByText("Founder")).toBeNull();
  });
});
