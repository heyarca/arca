import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { ScheduleIndicator } from "../components/ScheduleIndicator";

it("renders an accessible time for a scheduled run", () => {
  const at = "2027-01-01T12:00:00Z";
  render(<ScheduleIndicator at={at} />);
  const indicator = screen.getByLabelText(/Next run/);
  expect(indicator.getAttribute("datetime")).toBe(at);
  expect(indicator.getAttribute("title")).toBe(indicator.getAttribute("aria-label"));
});

it("omits absent or invalid schedules", () => {
  const { container, rerender } = render(<ScheduleIndicator />);
  expect(container.querySelector("time")).toBeNull();
  rerender(<ScheduleIndicator at="invalid" />);
  expect(container.querySelector("time")).toBeNull();
});
