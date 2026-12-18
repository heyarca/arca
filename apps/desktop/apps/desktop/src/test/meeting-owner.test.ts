import { describe, expect, it } from "vitest";
import { isMeetingOwner } from "../data/meetingOwner";

// The same table as iOS MeetingOwnerTests.swift. A wrong "yes" files someone
// else's task under the owner; a wrong "no" drops a task the owner took on.
const mine = (assignee: string | null, owner: string) => isMeetingOwner(assignee, owner);

describe("meeting owner", () => {
  it("blank and self words stay the owner's", () => {
    expect(mine(null, "박민성")).toBe(true);
    expect(mine("  ", "박민성")).toBe(true);
    expect(mine("나", "박민성")).toBe(true);
    expect(mine("Me", "")).toBe(true);
    expect(mine("본인", "박민성")).toBe(true);
  });
  it("no new self words", () => {
    expect(mine("myself", "Dana")).toBe(false);
    expect(mine("제가", "박민성")).toBe(false);
    expect(mine("내가", "박민성")).toBe(false);
  });
  it("an owner name ending in an honorific syllable still matches exactly", () => {
    expect(mine("김은씨", "김은씨")).toBe(true);
    expect(mine("박지님", "박지님")).toBe(true);
    expect(mine("김은씨 대표", "김은씨")).toBe(true);
    expect(mine("박지님 님", "박지님")).toBe(true);
    expect(mine("김은씨", "은씨")).toBe(true); // given-name-only owner whose name ends in 씨
    expect(mine("박지님", "지님")).toBe(true);
    expect(mine("은씨님", "김은씨")).toBe(true);
    expect(mine("Lee, Dana", "Lee, Dana")).toBe(true); // owner typed with a comma
    expect(mine("lee,  dana", "Lee, Dana")).toBe(true);
  });
  it("the owner's name in every usual form is mine", () => {
    expect(mine("박민성", "박민성")).toBe(true);
    expect(mine(" 박민성 ", "박민성")).toBe(true);
    expect(mine("민성", "박민성")).toBe(true); // given name of a 3-syllable owner
    expect(mine("박민성", "민성")).toBe(true); // onboarding typed the given name only
    expect(mine("이태민", "태민")).toBe(true);
    expect(mine("Dana Lee", "Dana Lee")).toBe(true);
    expect(mine("lee dana", "Dana Lee")).toBe(true);
    expect(mine("Dana", "Dana Lee")).toBe(true);
    expect(mine("Al", "Al Smith")).toBe(true); // a short given name is still a name
    expect(mine("Dana Lee", "Dana")).toBe(true); // onboarding typed the given name only
    expect(mine("Lee Dana", "Dana")).toBe(true);
    expect(mine("Al Smith", "Al")).toBe(true);
    expect(mine("민수", "남궁민수")).toBe(true); // compound surname
    expect(mine("남궁민수", "민수")).toBe(true);
  });
  it("honorifics, titles and shared tasks are still mine", () => {
    expect(mine("민성님", "박민성")).toBe(true);
    expect(mine("민성 님", "박민성")).toBe(true);
    expect(mine("민성 대표", "박민성")).toBe(true);
    expect(mine("서연 팀장님", "이서연")).toBe(true);
    expect(mine("민성, 지현", "박민성")).toBe(true);
    expect(mine("도윤 / 민성", "박민성")).toBe(true);
    expect(mine("Dana & Tom", "Dana")).toBe(true);
  });
  it("fragments and other people are not mine", () => {
    expect(mine("민", "박민성")).toBe(false);
    expect(mine("박", "박민성")).toBe(false);
    expect(mine("성", "박민성")).toBe(false);
    expect(mine("이서", "이서연")).toBe(false);
    expect(mine("Lee", "Dana Lee")).toBe(false);
    expect(mine("Park", "Minsung Park")).toBe(false);
    expect(mine("박민성호", "박민성")).toBe(false);
    expect(mine("민성희", "박민성")).toBe(false);
    expect(mine("김민성", "박민성")).toBe(false);
    expect(mine("Minsung Kim", "Minsung Park")).toBe(false);
    expect(mine("Danae", "Dana")).toBe(false);
    expect(mine("Alan", "Al")).toBe(false);
    expect(mine("A", "Al Smith")).toBe(false); // an initial
    expect(mine("Smith", "Al Smith")).toBe(false);
    expect(mine("남궁", "남궁민수")).toBe(false);
    expect(mine("궁민수", "남궁민수")).toBe(false);
    expect(mine("남궁민", "궁민")).toBe(false); // 남궁 + 민, not 남 + 궁민
    expect(mine("궁민", "남궁민")).toBe(false);
    expect(mine("Dana Lee Kim", "Dana")).toBe(false);
  });
  it("other names and speaker labels are not mine", () => {
    expect(mine("지현", "박민성")).toBe(false);
    expect(mine("Speaker 1", "박민성")).toBe(false);
    expect(mine("화자 2", "박민성")).toBe(false);
    expect(mine("팀", "박민성")).toBe(false);
  });
  it("separators only is not the owner's", () => {
    expect(mine(",", "박민성")).toBe(false);
    expect(mine(" / ", "박민성")).toBe(false);
    expect(mine("&", "Dana Lee")).toBe(false);
  });
  it("decomposed Hangul and full-width separators are the same names", () => {
    const nfdGiven = "민성".normalize("NFD");
    const nfdOwner = "박민성".normalize("NFD");
    expect(nfdGiven.length).not.toBe("민성".length);
    expect(mine(nfdGiven, "박민성")).toBe(true);
    expect(mine("민성", nfdOwner)).toBe(true);
    expect(mine("민성，지현", "박민성")).toBe(true);
    expect(mine("지현、민성", "박민성")).toBe(true);
    expect(mine("민，지현", "박민성")).toBe(false);
  });
});
