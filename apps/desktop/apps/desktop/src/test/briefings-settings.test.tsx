// Regression tests for the Briefings settings section: capability gating,
// consent before enable, revision-checked saves, run history with mapped
// reasons, explicit weather lookup, idempotent send-now and confirmed clear.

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
    expect(await screen.findByRole("switch", { name: labels.briefingEnable })).toBeTruthy();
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

  it("requires the processing consent before briefings can be enabled", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    const enable = await screen.findByRole("switch", { name: labels.briefingEnable }) as HTMLInputElement;
    expect(enable.disabled).toBe(true);
    fireEvent.click(screen.getByRole("checkbox", { name: labels.briefingConsent }));
    expect((screen.getByRole("switch", { name: labels.briefingEnable }) as HTMLInputElement).disabled).toBe(false);
    fireEvent.click(screen.getByRole("switch", { name: labels.briefingEnable }));
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSave }));
    await vi.waitFor(() => expect(api.saveSettings).toHaveBeenCalledWith(7,
      expect.objectContaining({ enabled: true, consentToModelProcessing: true })));
  });

  it("lists run history with kind, status and a mapped reason", async () => {
    const { data } = briefingData();
    openBriefings(data);
    const history = await screen.findByRole("list", { name: labels.briefingRecent });
    const rows = within(history).getAllByRole("listitem");
    expect(within(rows[0]!).getByText(labels.briefingRunMorning)).toBeTruthy();
    expect(within(rows[0]!).getByText(labels.briefingStatusDelivered)).toBeTruthy();
    expect(within(rows[1]!).getByText(labels.briefingStatusSuppressed)).toBeTruthy();
    expect(within(rows[1]!).getByText(labels.briefingReasonNoContent)).toBeTruthy();
  });

  it("sends a manual run with a fresh idempotent id and shows the queued outcome", async () => {
    const enabled = briefingState({ settings: { ...briefingSettingsBase, enabled: true, consentToModelProcessing: true } });
    const api = briefingApi(enabled);
    openBriefings(fixtureData({ briefings: api }));
    fireEvent.click(await screen.findByRole("button", { name: labels.briefingSendNow }));
    await vi.waitFor(() => expect(api.run).toHaveBeenCalledExactlyOnceWith(expect.stringMatching(/^.{8,}$/)));
    expect(await screen.findByText(labels.briefingStatusQueued)).toBeTruthy();
    const firstId = api.run.mock.calls[0]?.[0];
    fireEvent.click(screen.getByRole("button", { name: labels.briefingSendNow }));
    await vi.waitFor(() => expect(api.run).toHaveBeenCalledTimes(2));
    expect(api.run.mock.calls[1]?.[0]).not.toBe(firstId);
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
    fireEvent.click(screen.getByRole("button", { name: labels["briefingUseMacTimezone"] }));
    expect((screen.getByLabelText(labels.briefingTimezone) as HTMLInputElement).value).not.toBe("Not/AZone");
    expect(screen.queryByText(labels.briefingInvalidTimezone)).toBeNull();
  });

  it("keeps send now disabled until the saved settings enable and consent to briefings", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    const send = await screen.findByRole("button", { name: labels.briefingSendNow }) as HTMLButtonElement;
    expect(send.disabled).toBe(true);
    fireEvent.click(send);
    expect(api.run).not.toHaveBeenCalled();
  });

  it("polls a manual run while visible and never overwrites unsaved form edits", { timeout: 15_000 }, async () => {
    const enabled = briefingState({ settings: { ...briefingSettingsBase, enabled: true, consentToModelProcessing: true } });
    const delivered = briefingState({
      settings: enabled.settings,
      recentRuns: [
        { id: "run-9", kind: "manual", status: "delivered", createdAt: "2026-12-01T10:00:00+09:00", updatedAt: "2026-12-01T10:01:00+09:00", deliveredAt: "2026-12-01T10:01:00+09:00", reason: null, messageId: "brief-9" },
        ...enabled.recentRuns,
      ],
    });
    const api = briefingApi(enabled);
    api.state.mockResolvedValueOnce(enabled).mockResolvedValueOnce(delivered).mockResolvedValue(delivered);
    openBriefings(fixtureData({ briefings: api }));
    fireEvent.click(await screen.findByRole("button", { name: labels.briefingSendNow }));
    const line = await screen.findByRole("status");
    expect(within(line).getByText(labels.briefingStatusQueued)).toBeTruthy();
    // The person keeps typing while the run is followed in the background.
    fireEvent.change(screen.getByLabelText(labels.briefingMorningTime), { target: { value: "07:45" } });
    await vi.waitFor(() => {
      const status = screen.getByRole("status");
      expect(within(status).getByText(labels.briefingStatusDelivered)).toBeTruthy();
      expect((screen.getByLabelText(labels.briefingMorningTime) as HTMLInputElement).value).toBe("07:45");
    }, { timeout: 12_000 });
    expect(api.state.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("asks for confirmation before clearing the briefing history", async () => {
    const { api, data } = briefingData();
    openBriefings(data);
    fireEvent.click(await screen.findByRole("button", { name: labels.briefingClear }));
    const dialog = screen.getByRole("alertdialog", { name: labels.briefingClear });
    fireEvent.click(within(dialog).getByRole("button", { name: labels.cancel }));
    expect(api.clearHistory).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: labels.briefingClear }));
    fireEvent.click(within(screen.getByRole("alertdialog", { name: labels.briefingClear })).getByRole("button", { name: labels.briefingClearConfirmButton }));
    await vi.waitFor(() => expect(api.clearHistory).toHaveBeenCalledExactlyOnceWith(7));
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

  it("renders an unmapped reason as a fixed localized status without leaking raw text", async () => {
    const leaky = "status-503 https://provider.example/callback?token=1";
    const state = briefingState({
      recentRuns: [
        { id: "run-x", kind: "morning", status: "failed", createdAt: "2026-12-01T08:00:00+09:00", updatedAt: "2026-12-01T08:01:00+09:00", deliveredAt: null, reason: leaky, messageId: null },
        { id: "run-y", kind: "manual", status: "suppressed", createdAt: "2026-11-30T18:00:00+09:00", updatedAt: "2026-11-30T18:00:10+09:00", deliveredAt: null, reason: "validation:citation", messageId: null },
        { id: "run-z", kind: "deadline", status: "failed", createdAt: "2026-11-29T18:00:00+09:00", updatedAt: "2026-11-29T18:00:10+09:00", deliveredAt: null, reason: "status-503", messageId: null },
      ],
    });
    openBriefings(fixtureData({ briefings: briefingApi(state) }));
    const history = await screen.findByRole("list", { name: labels.briefingRecent });
    expect(within(history).getByText(labels.briefingReasonUnknown)).toBeTruthy();
    expect(within(history).getByText(labels.briefingReasonValidation.replace("{code}", "citation"))).toBeTruthy();
    expect(within(history).getByText(labels.briefingReasonSourceStatus.replace("{code}", "503"))).toBeTruthy();
    // Neither the raw unmapped reason nor its URL/provider text reaches the DOM.
    expect(document.body.textContent).not.toContain("provider.example");
    expect(document.body.textContent).not.toContain(leaky);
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
