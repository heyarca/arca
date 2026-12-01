import { describe, expect, it } from "vitest";
import { arcaReaction } from "../data/reaction";

describe("Arca's reaction", () => {
  it("fits the message and is never a system emoji", () => {
    expect(arcaReaction("yo")).toBe("wave");
    expect(arcaReaction("thanks!")).toBe("heart");
    expect(arcaReaction("고마워")).toBe("heart");
    expect(arcaReaction("build the release")).toBe("bolt");
    expect(arcaReaction("이거 만들어줘")).toBe("bolt");
    expect(arcaReaction("why is it slow?")).toBe("think");
    expect(arcaReaction("the login is broken")).toBe("wrench");
    expect(arcaReaction("ㅋㅋ 대박")).toBe("laugh");
    expect(arcaReaction("this is perfect")).toBe("fire");
    expect(arcaReaction("ok")).toBe("eyes");
    expect(arcaReaction("ok")).toBe(arcaReaction("ok"));
  });
});
