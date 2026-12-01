import { describe, expect, it } from "vitest";
import { deriveTaskTitle, TASK_TITLE_MAX } from "../data/taskTitle";

describe("deriveTaskTitle", () => {
  it("uses the first non-blank line and strips list markers", () => {
    expect(deriveTaskTitle("\n  \n- 로그인 버그 고치기\n두 번째 줄")).toBe("로그인 버그 고치기");
  });
  it("falls through blank candidates to the next one", () => {
    expect(deriveTaskTitle("  ", null, undefined, "## Draft the estimate")).toBe("Draft the estimate");
  });
  it("cuts long text to the limit with an ellipsis", () => {
    const title = deriveTaskTitle("가".repeat(100))!;
    expect(Array.from(title)).toHaveLength(TASK_TITLE_MAX);
    expect(title.endsWith("…")).toBe(true);
  });
  it("returns null when there is nothing to use", () => {
    expect(deriveTaskTitle("", "  \n ", null)).toBeNull();
  });
});
