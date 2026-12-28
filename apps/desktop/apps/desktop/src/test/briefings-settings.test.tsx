// Settings for Arca writing first: one switch that is on by default and applies at once, what the
// text says about reading and sending, why Arca is silent, revision-checked saves, what it told
// lately, "send now", and emptying the old Briefings chat.

import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Profile, settingsSections } from "../screens/Profile";
import { AppearanceProvider } from "../design/appearance";
import { useSignIn } from "../data/useSignIn";
import type { DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData, briefingApi, briefingSettingsBase, briefingState } from "./fixtures";
import { pickOption, selectTrigger } from "./select";

const labels = catalogs.en;

// The screen runs on the real sign-in hook, the same harness as the profile tests.
function Harness({ data }: { data: DesktopData }) {
  const signIn = useSignIn(data);
  return <Profile data={data} signIn={signIn} relay={null} initialSection="settings" />;
}

function renderSettings(data: DesktopData) {
  return render(
    <AppearanceProvider>
      <Harness data={data} />
    </AppearanceProvider>,
  );
}

function openBriefings(data: DesktopData) {
  renderSettings(data);
  fireEvent.click(screen.getByRole("tab", { name: labels["settingsUi.briefings"] }));
}

function briefingData(overrides: Partial<DesktopData> = {}) {
  const api = briefingApi();
  return { api, data: fixtureData({ briefings: api, ...overrides }) };
}

describe("briefing settings section", () => {
  it("appears only when the host has the briefings capability", () => {
    expect(settingsSections(fixtureData())).not.toContain("briefings");
    expect(settingsSections(fixtureData({ briefings: briefingApi() }))).toContain("briefings");
    renderSettings(fixtureData());
    expect(screen.queryByRole("tab", { name: labels["settingsUi.briefings"] })).toBeNull();
  });

  it("shows the section and the saved schedule values", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    expect((await screen.findByRole<HTMLInputElement>("switch", { name: labels.briefingEnable })).checked).toBe(true);
    expect(api.state).toHaveBeenCalledExactlyOnceWith();
    expect((screen.getByLabelText(labels.briefingMorningTime) as HTMLInputElement).value).toBe("08:00");
    expect((screen.getByLabelText(labels.briefingQuietStart) as HTMLInputElement).value).toBe("22:00");
    expect((screen.getByLabelText(labels.briefingQuietEnd) as HTMLInputElement).value).toBe("07:00");
    expect((screen.getByLabelText(labels.briefingTimezone) as HTMLInputElement).value).toBe("Asia/Seoul");
    expect(screen.getByText(labels.briefingWeatherPrivacy)).toBeTruthy();
    expect(screen.getByText(labels.briefingSourcePrivacy)).toBeTruthy();
  });

  it("saves edits with the loaded revision", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    fireEvent.change(await screen.findByLabelText(labels.briefingMorningTime), { target: { value: "07:30" } });
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenCalledExactlyOnceWith(7,
      expect.objectContaining({ morningTime: "07:30" })));
  });

  it("saves the picked briefing language and the kind of a new source", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    await screen.findByRole("switch", { name: labels.briefingEnable });
    pickOption(labels.briefingLanguage, labels.languageKorean);
    expect(selectTrigger(labels.briefingLanguage).textContent).toBe(labels.languageKorean);
    fireEvent.change(screen.getByLabelText(labels.briefingSourceLabel), { target: { value: "Weekly digest" } });
    fireEvent.change(screen.getByLabelText(labels.briefingSourceUrl), { target: { value: "https://example.com/feed.xml" } });
    pickOption(labels.briefingSourceKind, labels.briefingSourceFeed);
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSourceAdd }));
    expect(selectTrigger(labels.briefingSourceKind).textContent).toBe(labels.briefingSourcePage);
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenCalledExactlyOnceWith(7, expect.objectContaining({
      language: "ko", sources: [expect.objectContaining({ id: "src-1" }), expect.objectContaining({ label: "Weekly digest", url: "https://example.com/feed.xml", kind: "feed" })],
    })));
  });

  it("asks no question: the switch is on, says what Arca reads and sends, and an off is saved at once", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    const enable = await screen.findByRole<HTMLInputElement>("switch", { name: labels.briefingEnable });
    expect(enable.checked).toBe(true);
    expect(document.getElementById(enable.getAttribute("aria-describedby")!)?.textContent).toBe(labels.briefingReads);
    expect(screen.getByText(labels.briefingAlways)).toBeTruthy();
    expect(screen.queryByRole("checkbox", { name: /agree/i })).toBeNull();
    // An edit that is not saved yet stays an edit.
    fireEvent.change(screen.getByLabelText(labels.briefingMorningTime), { target: { value: "07:30" } });
    fireEvent.click(enable);
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenCalledExactlyOnceWith(7, { ...briefingSettingsBase, enabled: false }));
    await vi.waitFor(() => expect(enable.checked).toBe(false));
    expect((screen.getByLabelText(labels.briefingMorningTime) as HTMLInputElement).value).toBe("07:30");
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenLastCalledWith(8, { ...briefingSettingsBase, enabled: false, morningTime: "07:30" }));
  });

  it("says why Arca cannot write first, and only then", async () => {
    for (const [silent, text] of [["signedOut", labels.briefingSilentSignedOut], ["cannotRun", labels.briefingSilentCannotRun],
      ["pickModel", labels.briefingSilentPickModel]] as const) {
      const view = renderSettings(fixtureData({ briefings: briefingApi(briefingState({ silent })) }));
      fireEvent.click(screen.getByRole("tab", { name: labels["settingsUi.briefings"] }));
      expect(await screen.findByText(text)).toBeTruthy();
      expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.briefingSendNow }).disabled).toBe(true);
      view.unmount();
    }
    openBriefings(briefingData().data);
    await screen.findByRole("switch", { name: labels.briefingEnable });
    expect(screen.queryByText(labels.briefingSilentSignedOut)).toBeNull();
    expect(screen.queryByText(labels.briefingSilentCannotRun)).toBeNull();
    expect(screen.queryByText(labels.briefingSilentPickModel)).toBeNull();
  });

  it("follows the language of the chat and this Mac's time zone until one is chosen", async () => {
    const api = briefingApi(briefingState({ settings: { ...briefingSettingsBase, timezone: "" }, zone: "Europe/Lisbon" }));
    openBriefings(fixtureData({ briefings: api }));
    const zone = await screen.findByLabelText<HTMLInputElement>(labels.briefingTimezone);
    expect([zone.value, zone.placeholder]).toEqual(["", "Europe/Lisbon"]);
    expect(screen.queryByText(labels.briefingInvalidTimezone)).toBeNull();
    expect(selectTrigger(labels.briefingLanguage).textContent).toBe(labels.briefingLanguageAuto);
    pickOption(labels.briefingLanguage, labels.languageKorean);
    pickOption(labels.briefingLanguage, labels.briefingLanguageAuto);
    fireEvent.change(zone, { target: { value: "Asia/Tokyo" } });
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenCalledExactlyOnceWith(7, expect.objectContaining({ timezone: "Asia/Tokyo", language: null })));
  });

  it("lists what Arca told lately, and what it did not and why", async () => {
    const { data } = briefingData();
    openBriefings(data);
    const history = await screen.findByRole("list", { name: labels.briefingRecent });
    const rows = within(history).getAllByRole("listitem");
    expect(within(rows[0]!).getByText(labels.briefingEventMorning)).toBeTruthy();
    expect(within(rows[0]!).getByText(labels.briefingEventSaid)).toBeTruthy();
    expect(within(rows[1]!).getByText(labels.briefingEventRecording)).toBeTruthy();
    expect(within(rows[1]!).getByText(labels.briefingEventDropped)).toBeTruthy();
    expect(within(rows[1]!).getByText(labels.briefingWhyDeleted)).toBeTruthy();
  });

  it("asks for a message now, also with the switch off, under a fresh id each time", async () => {
    const api = briefingApi(briefingState({ settings: { ...briefingSettingsBase, enabled: false } }));
    openBriefings(fixtureData({ briefings: api }));
    fireEvent.click(await screen.findByRole("button", { name: labels.briefingSendNow }));
    await vi.waitFor(() => expect(api.run).toHaveBeenCalledExactlyOnceWith(expect.stringMatching(/^[A-Za-z0-9-]{8,}$/)));
    expect(await screen.findByText(labels.briefingEventWaiting)).toBeTruthy();
    // One at a time: the button waits for the answer.
    expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.briefingSendNow }).disabled).toBe(true);
  });

  it("shows a concise timezone error and blocks save until the zone is valid", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    fireEvent.change(await screen.findByLabelText(labels.briefingTimezone), { target: { value: "Not/AZone" } });
    expect(screen.getByText(labels.briefingInvalidTimezone)).toBeTruthy();
    const save = screen.getByRole("button", { name: labels.briefingSave }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    fireEvent.click(save);
    expect(api.saveSettings).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: labels.briefingUseMacTimezone }));
    expect((screen.getByLabelText(labels.briefingTimezone) as HTMLInputElement).value).toBe("");
    expect(screen.queryByText(labels.briefingInvalidTimezone)).toBeNull();
  });

  it("follows the asked message while visible and never overwrites unsaved form edits", { timeout: 15_000 }, async () => {
    const api = briefingApi();
    openBriefings(fixtureData({ briefings: api }));
    fireEvent.click(await screen.findByRole("button", { name: labels.briefingSendNow }));
    const line = await screen.findByRole("status");
    expect(within(line).getByText(labels.briefingEventWaiting)).toBeTruthy();
    const asked = await api.run.mock.results[0]!.value;
    api.state.mockResolvedValue(briefingState({ recent: [{ ...asked, status: "said", settledAt: "2026-12-01T10:01:00+09:00", messageId: "arca-9" }] }));
    // The person keeps typing while Arca writes.
    fireEvent.change(screen.getByLabelText(labels.briefingMorningTime), { target: { value: "07:45" } });
    await vi.waitFor(() => {
      expect(within(screen.getByRole("status")).getByText(labels.briefingEventSaid)).toBeTruthy();
      expect((screen.getByLabelText(labels.briefingMorningTime) as HTMLInputElement).value).toBe("07:45");
    }, { timeout: 12_000 });
    // Then another one can be asked for.
    expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.briefingSendNow }).disabled).toBe(false);
  });

  it("offers to empty the old Briefings chat only while it holds something, and asks first", async () => {
    const { data } = briefingData();
    const view = renderSettings(data);
    fireEvent.click(screen.getByRole("tab", { name: labels["settingsUi.briefings"] }));
    await screen.findByRole("switch", { name: labels.briefingEnable });
    expect(screen.queryByRole("button", { name: labels.briefingClear })).toBeNull();
    view.unmount();

    const api = briefingApi(briefingState({ oldMessages: 3 }));
    openBriefings(fixtureData({ briefings: api }));
    fireEvent.click(await screen.findByRole("button", { name: labels.briefingClear }));
    const dialog = screen.getByRole("alertdialog", { name: labels.briefingClear });
    fireEvent.click(within(dialog).getByRole("button", { name: labels.cancel }));
    expect(api.clearHistory).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: labels.briefingClear }));
    fireEvent.click(within(screen.getByRole("alertdialog", { name: labels.briefingClear })).getByRole("button", { name: labels.briefingClearConfirmButton }));
    await vi.waitFor(() => expect(api.clearHistory).toHaveBeenCalledExactlyOnceWith(7));
    expect(await screen.findByText(labels.briefingCleared)).toBeTruthy();
    expect(screen.queryByRole("button", { name: labels.briefingClear })).toBeNull();
  });

  it("looks up a weather location only when asked and saves the picked result", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    const search = await screen.findByLabelText(labels.briefingWeatherSearch);
    expect(api.locations).not.toHaveBeenCalled();
    fireEvent.change(search, { target: { value: "Yeouido" } });
    fireEvent.click(screen.getByRole("button", { name: labels.briefingWeatherLookup }));
    const results = await screen.findByRole("list", { name: labels.briefingWeatherResults });
    fireEvent.click(within(results).getByRole("button", { name: /Yeouido/ }));
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenCalledWith(7,
      expect.objectContaining({ weather: { name: "Yeouido", latitude: 37.52, longitude: 126.93 } })));
  });

  it("adds and removes an approved source", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    const list = await screen.findByRole("list", { name: labels.briefingApprovedSources });
    expect(within(list).getByText("Example feed")).toBeTruthy();
    fireEvent.click(within(list).getByRole("button", { name: labels.briefingSourceRemove }));
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenCalledWith(7, expect.objectContaining({ sources: [] })));
    fireEvent.change(screen.getByLabelText(labels.briefingSourceLabel), { target: { value: "Arca notes" } });
    fireEvent.change(screen.getByLabelText(labels.briefingSourceUrl), { target: { value: "https://arca.test/blog" } });
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSourceAdd }));
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenLastCalledWith(8,
      expect.objectContaining({ sources: [{ id: expect.any(String), label: "Arca notes", url: "https://arca.test/blog", kind: "page" }] })));
  });

  it("never shows the raw words of a failure", async () => {
    const leaky = "status-503 https://provider.example/callback?token=1";
    const state = briefingState({
      recent: [
        { id: "a", kind: "morning", status: "waiting", createdAt: "2026-12-01T08:00:00+09:00", settledAt: null, reason: leaky, messageId: null },
        { id: "b", kind: "task", status: "dropped", createdAt: "2026-11-30T18:00:00+09:00", settledAt: "2026-11-30T18:00:10+09:00", reason: leaky, messageId: null },
        { id: "c", kind: "deadline", status: "dropped", createdAt: "2026-11-29T18:00:00+09:00", settledAt: "2026-11-29T18:00:10+09:00", reason: "failed", messageId: null },
      ],
    });
    openBriefings(fixtureData({ briefings: briefingApi(state) }));
    const history = await screen.findByRole("list", { name: labels.briefingRecent });
    expect(within(history).getByText(labels.briefingWhyRetry)).toBeTruthy();
    expect(within(history).getByText(labels.briefingWhyFailed)).toBeTruthy();
    expect(document.body.textContent).not.toContain("provider.example");
    expect(document.body.textContent).not.toContain("503");
  });

  it("reports a revision conflict and reloads the latest state", async () => {
    const latest = briefingState({ revision: 8 });
    const api = briefingApi(briefingState());
    api.saveSettings.mockRejectedValueOnce({ code: "briefingConflict", message: "" });
    api.state.mockResolvedValueOnce(briefingState()).mockResolvedValueOnce(latest);
    openBriefings(fixtureData({ briefings: api }));
    fireEvent.change(await screen.findByLabelText(labels.briefingMorningTime), { target: { value: "07:30" } });
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    expect((await screen.findByRole("alert")).textContent).toContain(labels.briefingConflict);
    expect(api.state).toHaveBeenCalledTimes(2);
  });
});
