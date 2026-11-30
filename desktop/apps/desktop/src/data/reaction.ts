// Arca's own reaction to a message the person sent, Telegram style: one emoji that fits.
// Deterministic from the text, so a reloaded thread shows the same reactions.
const RULES: [RegExp, string][] = [
  [/\b(thanks?|thank you|thx|ty)\b|고마|감사|땡큐/i, "❤️"],
  [/^\s*(yo|hi|hey|hello|sup|hiya|gm|morning)\b|안녕|하이|ㅎㅇ|좋은 ?아침/i, "👋"],
  [/\b(bug|error|crash|broken|fail(ed|s|ing)?|fix)\b|버그|에러|오류|안 ?돼|고쳐|깨졌/i, "🛠️"],
  [/\b(ship|deploy|launch|release|build|run|make|create|write|implement|do it)\b|만들어|해줘|해 ?줘|배포|실행|빌드|작성|돌려/i, "⚡"],
  [/\b(lol|lmao|haha)\b|ㅋㅋ|ㅎㅎ|😂|🤣/i, "😂"],
  [/\b(great|awesome|nice|love|amazing|perfect)\b|최고|좋아|멋지|대박|완벽/i, "🔥"],
  [/[?？]\s*$|^(what|why|how|when|where|who|which|can|could|should|is|are|do|does)\b|뭐|왜|어떻게|언제|어디|누구|할까|인가/i, "🤔"],
];

export function arcaReaction(text: string): string {
  for (const [pattern, emoji] of RULES) if (pattern.test(text)) return emoji;
  return "👀";
}
