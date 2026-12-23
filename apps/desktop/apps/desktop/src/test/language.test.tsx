import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { catalogs, resolveLanguage } from "../strings/catalog";
import { dateAndTime, dayLabel, duration, relativeDay, transcriptTime } from "../strings/format";
import { fixtureData } from "./fixtures";
import { pickOption } from "./select";

describe("language catalog and preference", () => {
  it("covers every label in both languages with nonempty strings", () => {
    expect(Object.keys(catalogs.ko).sort()).toEqual(Object.keys(catalogs.en).sort());
    for (const catalog of Object.values(catalogs)) {
      expect(Object.values(catalog).every((copy) => copy.trim() !== "")).toBe(true);
    }
  });

  it("follows a Korean system language and persists an explicit English override", () => {
    vi.spyOn(navigator, "language", "get").mockReturnValue("ko-KR");
    const data = fixtureData();
    const first = render(<App data={data} />);
    expect(document.documentElement.lang).toBe("ko");
    fireEvent.click(screen.getByRole("button", { name: catalogs.ko.account }));
    fireEvent.click(screen.getByRole("tab", { name: catalogs.ko["settingsUi.appearance"] }));
    pickOption(catalogs.ko.language, catalogs.ko.languageEnglish);
    expect(document.documentElement.lang).toBe("en");
    first.unmount();
    render(<App data={data} />);
    expect(document.documentElement.lang).toBe("en");
    expect(resolveLanguage("system", "en-US")).toBe("en");
  });
});

describe("meeting formats", () => {
  it("compares calendar days in the display zone, not UTC or trailing 24-hour periods", () => {
    const before = "2026-03-08T07:55:00Z";
    const after = new Date("2026-03-08T08:05:00Z");
    expect(relativeDay(before, after, "America/Los_Angeles")).toBe("yesterday");
    expect(relativeDay(before, after, "Asia/Seoul")).toBe("today");
  });

  it("shortens a calendar day, names another year, and leaves other words alone", () => {
    const now = new Date(2026, 11, 22);
    expect([dayLabel("2026-12-18", "en", now), dayLabel("2027-01-05", "en", now), dayLabel("2026-12-18", "ko", now), dayLabel("next week", "en", now)])
      .toEqual(["Dec 18", "Jan 5, 2027", "12월 18일", "next week"]);
  });

  it("uses the chosen language for the hour cycle and duration units", () => {
    const when = "2026-11-26T13:05:00Z";
    expect(dateAndTime(when, "en", "UTC")).toMatch(/1:05\sPM/);
    expect(dateAndTime(when, "ko", "UTC")).toContain("13:05");
    // The year only when it is another one, by the calendar of that place.
    const newYear = new Date("2026-12-31T16:00:00Z");
    expect(dateAndTime(when, "en", "UTC", newYear)).toMatch(/^Nov 26, 1:05/);
    expect(dateAndTime(when, "en", "Asia/Seoul", newYear)).toMatch(/^Nov 26, 2026, 10:05/);
    expect(dateAndTime(when, "ko", "Asia/Seoul", newYear)).toBe("2026년 11월 26일 22:05");
    expect(duration(98, "en")).toBe("1 min");
    expect(duration(98, "ko")).toBe("1분");
    expect(transcriptTime(118, "ko")).toBe("1:58");
  });
});
