import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { catalogs, resolveLanguage } from "../strings/catalog";
import { dateAndTime, duration, relativeDay, transcriptTime } from "../strings/format";
import { fixtureData } from "./fixtures";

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
    // Swift profile rows navigate to Settings, where the real picker lives.
    fireEvent.click(screen.getByRole("button", { name: (accessible) => accessible.startsWith(catalogs.ko.language) }));
    fireEvent.change(screen.getByRole("combobox", { name: catalogs.ko.language }), { target: { value: "en" } });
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

  it("uses the chosen language for the hour cycle and duration units", () => {
    const when = "2026-11-26T13:05:00Z";
    expect(dateAndTime(when, "en", "UTC")).toMatch(/1:05\sPM/);
    expect(dateAndTime(when, "ko", "UTC")).toContain("13:05");
    expect(duration(98, "en")).toBe("1 min");
    expect(duration(98, "ko")).toBe("1분");
    expect(transcriptTime(118, "ko")).toBe("1:58");
  });
});
