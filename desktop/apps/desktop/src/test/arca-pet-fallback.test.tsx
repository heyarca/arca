import { fireEvent, render } from "@testing-library/react";
import { expect, it } from "vitest";
import { ArcaPet } from "../components/ArcaPet";

// A layer file that fails to load must never leave the browser's broken-image icon behind.
it("falls back to the finished character, without stacked eyes, when the typing body fails", () => {
  const { container } = render(<ArcaPet size="nav" typing colorId="blue" />);
  const body = container.querySelector("img")!;
  const bodySrc = body.getAttribute("src");
  expect(container.querySelectorAll(".typing-eye")).toHaveLength(2);
  fireEvent.error(body);
  const shown = container.querySelectorAll("img");
  expect(shown).toHaveLength(1);
  expect(shown[0]!.getAttribute("src")).not.toBe(bodySrc);
  expect(container.querySelectorAll(".typing-eye")).toHaveLength(0);
  fireEvent.error(shown[0]!);
  expect(container.querySelectorAll("img")).toHaveLength(0);
});
