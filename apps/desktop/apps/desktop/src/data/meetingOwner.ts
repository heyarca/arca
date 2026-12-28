// Whose meeting action item is it? The same rule as iOS
// (ArcaVoiceCore/MeetingOwner.swift); MeetingOwnerTests.swift and
// meeting-owner.test.ts check the same table.
//
// A name counts only as a whole name: "민", "박", "Lee" or "박민성호" are not
// 박민성 / Dana Lee, while "민성님", "민성 대표" and "민성, 지현" are.

const selfWords = new Set(["me", "owner", "나", "저", "본인"]);
const titles = new Set([
  "님", "씨", "대표", "대표님", "팀장", "팀장님", "매니저", "매니저님", "이사", "이사님",
  "실장", "실장님", "과장", "과장님", "부장", "부장님", "선배", "선배님", "pm", "ceo",
]);
const separators = [" and ", " 및 ", "&", "/", "·", "+", ";", "，", "、", "／", "＆"];
const compoundSurnames = new Set(["남궁", "제갈", "선우", "황보", "독고", "사공", "서문", "동방"]);

/** A name that is only a word for oneself, like "Me" or "나". */
export function isSelfWord(name: string): boolean {
  return selfWords.has(normalize(name));
}

/** The owner's items: named after them, "me", or nobody in particular. */
export function isMeetingOwner(assignee: string | null | undefined, ownerName: string): boolean {
  const raw = (assignee ?? "").trim();
  if (!raw) return true;
  const owner = normalize(ownerName);
  // The whole assignee is the owner's name, even one with a comma ("Lee, Dana").
  if (owner && normalize(raw) === owner) return true;
  return names(raw).some(name => matches(name, owner));
}

function normalize(s: string) {
  // NFC first: a decomposed (NFD) 민성 is the same name, but not the same code points.
  return s.normalize("NFC").toLowerCase().split(/\s+/).filter(Boolean).join(" ");
}

function names(assignee: string) {
  let s = normalize(assignee);
  for (const sep of separators) s = s.replaceAll(sep, ",");
  return s.split(",").map(normalize).filter(Boolean);
}

const length = (s: string) => Array.from(s).length;
const isHangul = (s: string) => s.length > 0 && /^[\uAC00-\uD7A3]+$/.test(s);

function matches(name: string, owner: string): boolean {
  if (selfWords.has(name)) return true;
  if (!owner) return false;
  // Exactly the owner, before any honorific is stripped ("김은씨" is a name).
  if (name === owner) return true;
  const tokens = name.split(" ");
  // "민성 대표", "서연 팀장님" → the name before the title.
  while (tokens.length > 1 && titles.has(tokens[tokens.length - 1]!)) tokens.pop();
  if (tokens.join(" ") === owner) return true;
  const ownerTokens = owner.split(" ");
  if (matchesName(tokens, owner, ownerTokens)) return true;
  // "민성님", "민성씨": tried after the name as written, which may end in 님/씨 itself.
  const only = tokens[0]!;
  if (tokens.length === 1 && isHangul(only) && length(only) >= 3 && (only.endsWith("님") || only.endsWith("씨"))) {
    return matchesName([only.slice(0, -1)], owner, ownerTokens);
  }
  return false;
}

function matchesName(tokens: string[], owner: string, ownerTokens: string[]): boolean {
  // The whole name, in either order: "Dana Lee" / "lee dana".
  if ([...tokens].sort().join(" ") === [...ownerTokens].sort().join(" ")) return true;
  if (tokens.length === 1 && ownerTokens.length === 1 && isHangul(owner) && isHangul(tokens[0]!)) {
    // "박민성" in onboarding, "민성" in the notes, or the reverse.
    return given(owner) === tokens[0] || given(tokens[0]!) === owner;
  }
  // "Dana" / "Al" for Dana Lee / Al Smith: the given name, if it is more than
  // an initial. A surname alone ("Lee", "Park") is not enough.
  if (tokens.length === 1 && ownerTokens.length >= 2 && length(ownerTokens[0]!) >= 2) return tokens[0] === ownerTokens[0];
  // An owner set up as just "Dana": "Dana Lee", or "Lee Dana" in family-name order.
  if (ownerTokens.length === 1 && tokens.length === 2 && length(owner) >= 2) return tokens.includes(owner);
  return false;
}

/** 박민성 → 민성, 남궁민수 → 민수. Undefined when the given name cannot be told apart. */
function given(fullName: string) {
  const chars = Array.from(fullName);
  const compound = compoundSurnames.has(chars.slice(0, 2).join(""));
  // 남궁민 / 선우진: 남궁+민 or 남+궁민? Unknown, so no given name to match.
  if (chars.length === 3) return compound ? undefined : chars.slice(1).join("");
  if (chars.length === 4 && compound) return chars.slice(2).join("");
  return undefined;
}
