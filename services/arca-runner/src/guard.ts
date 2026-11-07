// Outward, hard-to-undo actions (send, pay, publish, deploy) never start a worker: they need Min's approval first.
// ponytail: keyword match; false positives only fall back to an approval answer. Swap for a classifier if they pile up.
const OUTWARD = /(보내|발송|전송|송금|이체|결제|게시|배포|포스팅|\b(send|pay|publish|post|tweet|deploy)\b)/i;
export const isOutward = (text: string) => OUTWARD.test(text);
