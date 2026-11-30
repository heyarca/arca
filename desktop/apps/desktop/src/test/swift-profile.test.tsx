import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Profile } from "../screens/Profile";
import { AppearanceProvider } from "../design/appearance";
import type { DesktopData } from "../data/contract";
import { useRelay } from "../data/useRelay";
import { useSignIn } from "../data/useSignIn";
import type { AccountIdentity } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, identity, relayConnection, snapshot } from "./fixtures";

const labels = catalogs.en;
type Section = "profile" | "settings";

// The screen runs on the native sign-in and relay hooks; the harness mirrors
// the App shell wiring so these tests stay on the real data flow.
function RelayProfile({ data, signIn, identity, initialSection }: {
  data: DesktopData;
  signIn: ReturnType<typeof useSignIn>;
  identity: AccountIdentity;
  initialSection?: Section;
}) {
  const relay = useRelay(data, signIn, identity);
  return <Profile signIn={signIn} relay={relay} initialSection={initialSection} />;
}

function Harness({ data, initialSection }: { data: DesktopData; initialSection?: Section }) {
  const signIn = useSignIn(data);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  return identity ? (
    <RelayProfile key={`${identity.userId}:${identity.organizationId}`}
      data={data} signIn={signIn} identity={identity} initialSection={initialSection} />
  ) : (
    <Profile signIn={signIn} relay={null} initialSection={initialSection} />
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
  return screen.findByRole("button", { name: (accessible) => accessible.startsWith(name) });
}

describe("Swift profile board", () => {
  it("renders the centered identity header with initials and the fallback name", async () => {
    renderProfile();
    await screen.findByText(labels["profileUi.myCard"]);
    const header = document.querySelector(".swift-profile-header");
    expect(header).toBeTruthy();
    expect(within(header as HTMLElement).getByText(labels.me)).toBeTruthy();
    expect(document.querySelector(".swift-profile-avatar")?.textContent).toBe("M");
  });

  it("keeps the native sign-in flow inside the My card", async () => {
    renderProfile();
    fireEvent.click(await screen.findByRole("button", { name: labels.signIn }));
    expect(await screen.findByText(labels.signInWaiting)).toBeTruthy();
    fireEvent.click(await rowButton(labels.checkAgain));
    expect(await screen.findByText(identity.email)).toBeTruthy();
    expect(screen.getByRole("button", { name: labels.signOut })).toBeTruthy();
  });

  it("lists Swift-only settings as unavailable rows without controls", async () => {
    renderProfile();
    await screen.findByText(labels["profileUi.myCard"]);
    for (const key of ["profileUi.notchArca", "profileUi.floatingArca", "profileUi.autonomy", "profileUi.storage"] as const) {
      expect(screen.getByText(labels[key])).toBeTruthy();
      expect(screen.queryByRole("button", { name: (accessible) => accessible.startsWith(labels[key]) })).toBeNull();
    }
    expect(screen.getAllByText(labels["profileUi.unavailable"]).length).toBe(4);
  });

  it("explains local recordings versus the read-only synced library without metrics", async () => {
    renderProfile();
    await screen.findByText(labels["profileUi.thisMac"]);
    expect(screen.getByText(labels["profileUi.localRecordings"])).toBeTruthy();
    expect(screen.getByText(labels["profileUi.localOnly"])).toBeTruthy();
    expect(screen.getByText(labels["profileUi.syncedLibrary"])).toBeTruthy();
    expect(screen.getByText(labels["profileUi.readOnly"])).toBeTruthy();
    expect(screen.getByText(labels.syncReadOnly)).toBeTruthy();
    const card = screen.getByText(labels["profileUi.thisMac"]).closest("section");
    expect(card?.textContent).not.toMatch(/\d/);
  });

  it("renders the shared companion pet without invented level metrics", async () => {
    renderProfile();
    await screen.findByText(labels["profileUi.myCard"]);
    expect(document.querySelector(".swift-profile-companion .arca-pet")).toBeTruthy();
    const board = document.querySelector(".swift-profile-board");
    expect(board?.textContent).not.toMatch(/XP|Level|Readiness|Gmail|Slack/);
  });

  it("shows the attached GitHub relay through the shared attach flow", async () => {
    renderProfile({ data: fixtureData({
      signInState: async () => snapshot({ status: "linked", identity }, { relayGeneration: 1 }),
      restoreRelay: async () => ({ generation: 1, value: relayConnection }),
    }) });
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
