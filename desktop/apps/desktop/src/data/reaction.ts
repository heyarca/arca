// Arca's own reaction to a message the person sent, Telegram style: one glyph that fits.
// Deterministic from the text, so a reloaded thread shows the same reactions. The glyphs are Arca's
// own artwork (components/ArcaReaction.tsx), never system emoji.
import type { StringKey } from "../strings/catalog";

export type ReactionId = "heart" | "wave" | "wrench" | "bolt" | "laugh" | "fire" | "think" | "eyes";

const RULES: [RegExp, ReactionId][] = [
  [/\b(thanks?|thank you|thx|ty)\b|고마|감사|땡큐/i, "heart"],
  [/^\s*(yo|hi|hey|hello|sup|hiya|gm|morning)\b|안녕|하이|ㅎㅇ|좋은 ?아침/i, "wave"],
  [/\b(bug|error|crash|broken|fail(ed|s|ing)?|fix)\b|버그|에러|오류|안 ?돼|고쳐|깨졌/i, "wrench"],
  [/\b(ship|deploy|launch|release|build|run|make|create|write|implement|do it)\b|만들어|해줘|해 ?줘|배포|실행|빌드|작성|돌려/i, "bolt"],
  [/\b(lol|lmao|haha)\b|ㅋㅋ|ㅎㅎ|😂|🤣/i, "laugh"],
  [/\b(great|awesome|nice|love|amazing|perfect)\b|최고|좋아|멋지|대박|완벽/i, "fire"],
  [/[?？]\s*$|^(what|why|how|when|where|who|which|can|could|should|is|are|do|does)\b|뭐|왜|어떻게|언제|어디|누구|할까|인가/i, "think"],
];

export function arcaReaction(text: string): ReactionId {
  for (const [pattern, id] of RULES) if (pattern.test(text)) return id;
  return "eyes";
}

const NAMES: Record<ReactionId, StringKey> = {
  heart: "reactionHeart", wave: "reactionWave", wrench: "reactionWrench", bolt: "reactionBolt",
  laugh: "reactionLaugh", fire: "reactionFire", think: "reactionThink", eyes: "reactionEyes",
};
export const reactionName = (id: ReactionId): StringKey => NAMES[id];
