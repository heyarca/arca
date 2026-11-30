import { expect, it } from "vitest";
import { promisesThisWeek, type LocalIndex } from "../data/localMeetings";

it("uses the local Monday to Sunday week and falls back to the meeting date only for undated promises", () => {
  const current = new Date(2026, 11, 1, 9);
  const row = (due: string | null, createdAt = current.getTime()) => ({
    id: "sample", createdAt, promise: {who:"Mina",what:"Report",due,segment:0,beneficiary:null}
  });
  const index: LocalIndex = { meetings: [], promises: [row("2026-11-29"), row("2026-12-06"), row(null), row("2026-12-07"), row("2026-11-30"), row(null,new Date(2026,10,29).getTime())] };
  expect(promisesThisWeek(index,current).map(r => r.promise.due)).toEqual(["2026-11-30","2026-12-06",null]);
});
