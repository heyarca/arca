import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Profile } from "../screens/Profile";
import { AppearanceProvider } from "../design/appearance";
import type { CloudProfile, DesktopData, SignInSnapshot } from "../data/contract";
import type { AccountIdentity } from "../data/contract";
import { useCloudProfile } from "../data/useCloudProfile";
import { useRelay } from "../data/useRelay";
import { useSignIn } from "../data/useSignIn";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, identity, snapshot } from "./fixtures";

const en = catalogs.en;

const saved: CloudProfile = {
  displayName: "Jules Yeo", headline: "Founder", company: "Arca Labs",
  avatarUrl: "", companyUrl: "https://arca.example", sources: [{ kind: "domain", label: "arca.example", url: null, confidence: 0.5 }],
};
const otherIdentity: AccountIdentity = { ...identity, userId: "second-user", email: "second@example.invalid" };

// The wiring the App shell uses: the real sign-in, relay and cloud-profile
// hooks feed the sectioned settings sheet, so the editor runs on real data flow.
function SignedInProfile({ data, signIn, identity: owner, cloudProfile, reload }: {
  data: DesktopData; signIn: ReturnType<typeof useSignIn>; identity: AccountIdentity;
  cloudProfile: CloudProfile | null; reload: () => void;
}) {
  const relay = useRelay(data, signIn, owner);
  return <Profile data={data} signIn={signIn} relay={relay} cloudProfile={cloudProfile} initialSection="profile"
    reloadCloudProfile={reload} onOpenPeople={() => {}} />;
}

function Harness({ data }: { data: DesktopData }) {
  const signIn = useSignIn(data);
  const owner = signIn.state.status === "linked" ? signIn.state.identity : null;
  const { profile: cloudProfile, reload } = useCloudProfile(data, owner);
  return owner
    ? <SignedInProfile key={signIn.ownerGeneration} data={data} signIn={signIn} identity={owner}
      cloudProfile={cloudProfile} reload={reload} />
    : <Profile data={data} signIn={signIn} relay={null} cloudProfile={cloudProfile} initialSection="profile"
      onOpenPeople={() => {}} />;
}

/** A mutable fake profile service: the saved row, its reads, and the sign-in events. */
function profileService({ row = saved, saveImpl, otherRead }: {
  row?: CloudProfile | null;
  saveImpl?: (profile: CloudProfile) => Promise<CloudProfile>;
  /** The second account's read; it answers an empty row at once by default. */
  otherRead?: () => Promise<CloudProfile>;
} = {}) {
  let current = row;
  let currentIdentity: AccountIdentity = identity;
  let revision = 0;
  let listener: ((change: SignInSnapshot) => void) | null = null;
  const cloudProfile = vi.fn(async (): Promise<CloudProfile> => {
    // Each owner reads its own row: the second account has not saved one yet.
    if (currentIdentity !== identity) {
      if (otherRead) return otherRead();
      return { displayName: "", headline: "", company: "", avatarUrl: "", companyUrl: null, sources: [] };
    }
    if (current === null) throw { kind: "cloud", error: { kind: "server", endpoint: "profile", status: 503 } };
    return current;
  });
  const save = vi.fn<(profile: CloudProfile) => Promise<CloudProfile>>(
    saveImpl ?? (async profile => { current = profile; return profile; }));
  const data = fixtureData({
    signInState: async () => snapshot(
      { status: "linked", identity: currentIdentity },
      { revision: ++revision, ownerGeneration: currentIdentity === identity ? 1 : 2 }),
    subscribeSignIn: async (onState: (change: SignInSnapshot) => void) => {
      listener = onState;
      return () => { listener = null; };
    },
    cloudProfile,
    saveCloudProfile: save,
  });
  return {
    data, cloudProfile, save,
    /** The account changes underneath: a new owner arrives over the sign-in event. */
    switchAccount() {
      currentIdentity = otherIdentity;
      // The push and the following reads stay monotone, like the real snapshot stream.
      listener?.(snapshot({ status: "linked", identity: otherIdentity }, { revision: ++revision, ownerGeneration: 2 }));
    },
  };
}

function renderProfile(data: DesktopData) {
  return render(
    <AppearanceProvider>
      <LanguageProvider>
        <Harness data={data} />
      </LanguageProvider>
    </AppearanceProvider>,
  );
}

const pane = () => document.querySelector(".settings-pane") as HTMLElement;
const editor = () => document.querySelector(".profile-editor");
const editorFields = () => within(document.querySelector(".profile-editor") as HTMLElement).getAllByRole("textbox") as HTMLInputElement[];

afterEach(() => localStorage.removeItem("appLanguage"));

describe("Settings → Account profile editor", () => {
  it("loads the saved row, edits the three fields, saves, and shows the server-confirmed values", async () => {
    localStorage.setItem("appLanguage", "en");
    const service = profileService();
    renderProfile(service.data);
    await screen.findByText("Founder");
    fireEvent.click(within(pane()).getByRole("button", { name: en["profileUi.editProfile"] }));
    expect(editorFields().map(field => field.value)).toEqual(["Jules Yeo", "Founder", "Arca Labs"]);
    fireEvent.change(editorFields()[0]!, { target: { value: "  Junho Yeo  " } });
    fireEvent.click(within(editor() as HTMLElement).getByRole("button", { name: en.saSave }));
    // The PUT carries the untouched row fields through: the cloud replaces the row wholesale.
    expect(service.save).toHaveBeenCalledWith({ ...saved, displayName: "  Junho Yeo  " });
    // The editor closes and the card re-reads the row the server confirmed.
    await screen.findByText("Junho Yeo");
    expect(service.cloudProfile).toHaveBeenCalledTimes(2);
    expect(editor()).toBeNull();
  });

  it("keeps the editor open with the typed values when the save fails offline", async () => {
    localStorage.setItem("appLanguage", "en");
    const service = profileService({
      saveImpl: async () => { throw { kind: "cloud", error: { kind: "http", error: { kind: "requestFailed" } } }; },
    });
    renderProfile(service.data);
    await screen.findByText("Founder");
    fireEvent.click(within(pane()).getByRole("button", { name: en["profileUi.editProfile"] }));
    fireEvent.change(editorFields()[0]!, { target: { value: "New name" } });
    fireEvent.click(within(editor() as HTMLElement).getByRole("button", { name: en.saSave }));
    expect((await within(editor() as HTMLElement).findByRole("alert")).textContent).toBe(en["profileUi.profileSaveFailed"]);
    // Nothing was overwritten: the row keeps its values and the editor still holds the typed text.
    expect(service.cloudProfile).toHaveBeenCalledTimes(1);
    expect(editorFields()[0]!.value).toBe("New name");
  });

  it("offers no editor after a failed load, so blanks can never overwrite a saved profile", async () => {
    localStorage.setItem("appLanguage", "en");
    const service = profileService({ row: null });
    renderProfile(service.data);
    await screen.findByText(identity.email);
    expect(within(pane()).queryByRole("button", { name: en["profileUi.editProfile"] })).toBeNull();
    expect(editor()).toBeNull();
  });

  it("closes the editor and drops a pending save when the account changes mid-edit", async () => {
    localStorage.setItem("appLanguage", "en");
    // A holder object: TypeScript cannot see the executor assign the release
    // closure, so a plain `let` narrows to never at the call site.
    const release = { run: () => {} };
    const pending = new Promise<CloudProfile>(resolve => { release.run = () => resolve(saved); });
    const service = profileService({ saveImpl: () => pending });
    renderProfile(service.data);
    await screen.findByText("Founder");
    fireEvent.click(within(pane()).getByRole("button", { name: en["profileUi.editProfile"] }));
    fireEvent.change(editorFields()[0]!, { target: { value: "Renamed on the old account" } });
    fireEvent.click(within(editor() as HTMLElement).getByRole("button", { name: en.saSave }));

    service.switchAccount();
    // The old account's fields disappear; the other account renders instead.
    await screen.findByText(otherIdentity.email);
    expect(editor()).toBeNull();
    await waitFor(() => expect(screen.queryByText("Jules Yeo")).toBeNull());

    // The stale reply finally arrives and lands nowhere.
    release.run();
    await waitFor(() => expect(service.save).toHaveBeenCalled());
    await waitFor(() => expect(screen.queryByText("Jules Yeo")).toBeNull());
    expect(within(pane()).queryByRole("alert")).toBeNull();
    expect(editor()).toBeNull();
  });

  it("never shows or offers the previous account's row while the new account's read is pending", async () => {
    localStorage.setItem("appLanguage", "en");
    const service = profileService({ otherRead: () => new Promise<CloudProfile>(() => {}) });
    renderProfile(service.data);
    await screen.findByText("Founder");

    service.switchAccount();
    await screen.findByText(otherIdentity.email);
    expect(screen.queryByText("Jules Yeo")).toBeNull();
    expect(screen.queryByText("Founder")).toBeNull();
    expect(screen.queryByText("Arca Labs")).toBeNull();
    expect(within(pane()).queryByRole("button", { name: en["profileUi.editProfile"] })).toBeNull();
    expect(service.save).not.toHaveBeenCalled();
  });
});
