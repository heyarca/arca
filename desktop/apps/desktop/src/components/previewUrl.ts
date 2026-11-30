/** Local dev servers only. Check the literal authority before Chromium normalizes IPv4 aliases. */
export function previewUrl(value: unknown): string | null {
  if (typeof value !== "string" || /[\s\\\p{Cc}]/u.test(value) ||
      !/^https?:\/\/(?:localhost|127\.0\.0\.1)(?::\d{1,5})?(?:[/?#]|$)/i.test(value)) return null;
  try {
    const url = new URL(value);
    return url.port === "0" ? null : url.href;
  } catch { return null; }
}

export function previewAddress(input: string): string | null {
  const value = input.trim();
  return previewUrl(/^\d{1,5}$/.test(value) ? "http://localhost:" + value : value);
}

/** Keep a bounded suffix so a URL split across PTY frames or ANSI color spans can complete. */
export function terminalUrlDetector() {
  let tail = "";
  return (chunk: string): string | null => {
    tail = (tail + chunk).slice(-8192);
    // eslint-disable-next-line no-control-regex -- ANSI CSI sequences delimit colored terminal output.
    const clean = tail.replace(/\u001b\[[0-?]*[ -/]*[@-~]/g, "");
    // eslint-disable-next-line no-control-regex -- A terminal control byte ends a printed URL.
    const matches = clean.match(/https?:\/\/[^\s\u0000-\u001f<>"']+/gi) ?? [];
    for (const match of matches.reverse()) {
      if (!/^https?:\/\/(?:localhost|127\.0\.0\.1):\d/i.test(match)) continue;
      const url = previewUrl(match.replace(/[),.;]+$/, ""));
      if (url) return url;
    }
    return null;
  };
}
