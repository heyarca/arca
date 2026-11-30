import { describe, expect, it } from "vitest";
import { arcaReaction } from "../data/reaction";

describe("Arca's reaction", () => {
  it("fits the message", () => {
    expect(arcaReaction("yo")).toBe("👋");
    expect(arcaReaction("thanks!")).toBe("❤️");
    expect(arcaReaction("고마워")).toBe("❤️");
    expect(arcaReaction("build the release")).toBe("⚡");
    expect(arcaReaction("이거 만들어줘")).toBe("⚡");
    expect(arcaReaction("why is it slow?")).toBe("🤔");
    expect(arcaReaction("the login is broken")).toBe("🛠️");
    expect(arcaReaction("ok")).toBe("👀");
  });
});
