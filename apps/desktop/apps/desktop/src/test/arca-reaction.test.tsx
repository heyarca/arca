import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { ArcaReaction } from "../components/ArcaReaction";
import type { ReactionId } from "../data/reaction";

const ids: ReactionId[] = ["heart", "wave", "wrench", "bolt", "laugh", "fire", "think", "eyes"];

it("draws every reaction as inline SVG with a label and no emoji text", () => {
  for (const id of ids) {
    const { unmount } = render(<ArcaReaction id={id} label={`reaction ${id}`} />);
    const mark = screen.getByRole("img", { name: `reaction ${id}` });
    expect(mark.querySelector("svg path, svg rect, svg ellipse")).not.toBeNull();
    expect(mark.textContent).toBe("");
    unmount();
  }
});

it("only a fresh reaction plays its entrance", () => {
  const { rerender } = render(<ArcaReaction id="heart" label="a" fresh />);
  expect(screen.getByRole("img").getAttribute("data-fresh")).toBe("true");
  rerender(<ArcaReaction id="heart" label="a" />);
  expect(screen.getByRole("img").getAttribute("data-fresh")).toBeNull();
});
