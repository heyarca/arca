const LONG_TURN_MS = 60_000;
const duplicateWords = /^(please|could|would|should|about|this|that|with|from|have|will|need|want|look|into|also|make|check|with|thing|task)$/;
const topicWords = (text: string) =>
  new Set((text.toLowerCase().match(/[\p{L}\p{N}]{3,}/gu) ?? []).filter(word => !duplicateWords.test(word)));

/** After a minute, queue an explicit topic switch or a new request with no shared topic terms.
 * Short replies, corrections and ambiguous follow-ups stay with the running turn. */
export function queueSeparateTask(text: string, prompt: string, startedAt: string | undefined, now = Date.now()) {
  if (!startedAt || !(now - Date.parse(startedAt) >= LONG_TURN_MS)) return false;
  if (/^(?:separately|unrelated|different topic|new task|switch(?:ing)? topics?|별개로|별도로|다른 주제|새(?:로운)? 작업)(?:[\s,:.!]|$)/i.test(text)) return true;
  if (!/^(?:also|can you|could you|please|그리고|추가로|혹시)\s/i.test(text)) return false;
  const previous = topicWords(prompt);
  const next = topicWords(text);
  return previous.size >= 2 && next.size >= 3 && [...next].every(word => !previous.has(word));
}
