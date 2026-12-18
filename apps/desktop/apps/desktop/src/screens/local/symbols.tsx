import type { ReactNode } from "react";

/**
 * Simplified redrawings of the SF Symbols the Swift Condition screen uses.
 * The Swift repo ships no SVG source for SF Symbols, so these are local
 * approximations at the same size and stroke weight — not Apple artwork.
 * They inherit `currentColor` like the shared Icon component does.
 */
const symbols = {
  "bolt.heart": <><path d="M12 21c-4.6-3.2-8.5-6.3-8.5-10.4A4.6 4.6 0 0 1 8.1 6c1.6 0 3 .8 3.9 2.1A4.7 4.7 0 0 1 15.9 6a4.6 4.6 0 0 1 4.6 4.6c0 4.1-3.9 7.2-8.5 10.4Z" /><path d="m12.8 8.5-2.9 4h3.4l-2.4 3.4" /></>,
  "waveform.path.ecg": <><path d="M2 12h3l2-4 3 8 2.5-6 1.5 3h8" /></>,
  "moon.zzz": <><path d="M20.2 14.1A8.2 8.2 0 0 1 9.9 3.8a8.2 8.2 0 1 0 10.3 10.3Z" /><path d="M14.5 3.5h4l-4 4h4" /><path d="M15.5 10h3.5l-3.5 3.5h3.5" strokeWidth={1.4} /></>,
  target: <><circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="4.5" /><circle cx="12" cy="12" r="1" fill="currentColor" stroke="none" /></>,
  "clock.badge.checkmark": <><path d="M21 12.5a9 9 0 1 1-7.5-7.4" /><path d="M12 7v5l3.2 1.9" /><path d="m16.2 10.7 2.1 2.1 3.4-3.9" strokeWidth={1.9} /></>,
  "bed.double": <><path d="M3 18v-7.5A2.5 2.5 0 0 1 5.5 8h13A2.5 2.5 0 0 1 21 10.5V18" /><path d="M3 15h18" /><path d="M7 8V6.5A1.5 1.5 0 0 1 8.5 5h7A1.5 1.5 0 0 1 17 6.5V8" /></>,
  "fork.knife": <><path d="M7 3v6a2 2 0 0 0 4 0V3" /><path d="M9 3v18" /><path d="M16 3c-1.2 1-2 2.8-2 5 0 1.7.7 3 2 3.4V21" /><path d="M16 3v8.4" /></>,
  sparkles: <><path d="M12 4.5 13.6 9l4.4 1.5-4.4 1.5L12 16.5 10.4 12 6 10.5 10.4 9Z" /><path d="M18.8 3.2 19.5 5l1.8.7-1.8.7-.7 1.8-.7-1.8L16.3 5.7l1.8-.7Z" strokeWidth={1.4} /><path d="m5.3 15.4.6 1.5 1.5.6-1.5.6-.6 1.5-.6-1.5-1.5-.6 1.5-.6Z" strokeWidth={1.4} /></>,
  "shield.lefthalf.filled": <><path d="M12 3 5 5.8v5.4c0 4.6 3 7.9 7 9.8 4-1.9 7-5.2 7-9.8V5.8Z" /><path d="M12 3v18c4-1.9 7-5.2 7-9.8V5.8Z" fill="currentColor" stroke="none" /></>,
  "heart.text.square": <><rect x="3" y="3" width="18" height="18" rx="4.5" /><path d="M12 14.7c-2.3-1.6-4-3.1-4-5a2.2 2.2 0 0 1 4-1.3 2.2 2.2 0 0 1 4 1.3c0 1.9-1.7 3.4-4 5Z" strokeWidth={1.4} /></>,
  "heart.text.square.fill": <><rect x="3" y="3" width="18" height="18" rx="4.5" fill="currentColor" stroke="none" /><path d="M12 15.2c-2.5-1.7-4.3-3.3-4.3-5.3a2.3 2.3 0 0 1 4.3-1.3 2.3 2.3 0 0 1 4.3 1.3c0 2-1.8 3.6-4.3 5.3Z" fill="var(--bg, #fff)" stroke="none" /></>,
  "iphone.and.arrow.forward": <><rect x="8" y="3" width="11" height="18" rx="2.8" /><path d="M12.3 18h2.4" /><path d="M4.5 9.5H1.8m0 0L3.4 8M1.8 9.5l1.6 1.5" transform="translate(1 2.5)" /><path d="M2.8 12h5.2" strokeWidth={1.7} /></>,
  "exclamationmark.triangle": <><path d="M10.3 4.2 2.9 17.5A2 2 0 0 0 4.6 20.5h14.8a2 2 0 0 0 1.7-3L13.7 4.2a2 2 0 0 0-3.4 0Z" /><path d="M12 9.5v4.4" /><circle cx="12" cy="17" r="1" fill="currentColor" stroke="none" /></>,
  "pause.circle": <><circle cx="12" cy="12" r="9" /><path d="M10.2 9.2v5.6M13.8 9.2v5.6" /></>,
  "checkmark.circle.fill": <><circle cx="12" cy="12" r="9.4" fill="currentColor" stroke="none" /><path d="m7.8 12.4 2.7 2.7 5.6-6" stroke="var(--surface, #fff)" strokeWidth={2} /></>,
  "arrow.right.circle.fill": <><circle cx="12" cy="12" r="9.4" fill="currentColor" stroke="none" /><path d="M8 12h7.2m0 0-2.7-2.7M15.2 12l-2.7 2.7" stroke="var(--bg, #fff)" strokeWidth={1.8} /></>,
  "person.fill.checkmark": <><circle cx="10" cy="8" r="3.6" fill="currentColor" stroke="none" /><path d="M3.5 19.4c.7-3.2 3.3-5 6.5-5 1.5 0 2.9.4 4 1.2" fill="none" /><path d="m14.8 16.9 1.9 1.9 3.8-4.2" strokeWidth={1.9} /></>,
  "arrow.triangle.2.circlepath": <><path d="M4.5 10a7.6 7.6 0 0 1 13.3-2.4l1.7 1.7m0-4v4h-4M19.5 14a7.6 7.6 0 0 1-13.3 2.4l-1.7-1.7m0 4v-4h4" strokeWidth={1.8} /></>,
  "arrow.up.right": <><path d="M7 17 17 7m0 0H9.5M17 7v7.5" strokeWidth={2.2} /></>,
  "arrow.down.right": <><path d="M7 7l10 10m0 0V9.5M17 17H9.5" strokeWidth={2.2} /></>,
  star: <path d="m12 3.6 2.5 5.2 5.7.7-4.2 3.9 1.1 5.6-5.1-2.8-5.1 2.8 1.1-5.6L3.8 9.5l5.7-.7Z" fill="currentColor" stroke="none" />,
  search: <><circle cx="11" cy="11" r="6.5" /><path d="m15.8 15.8 4 4" /></>,
  xmark: <path d="M6 6l12 12M18 6 6 18" />,
  "info.circle": <><circle cx="12" cy="12" r="9" /><path d="M12 11v5" /><circle cx="12" cy="8" r="1" fill="currentColor" stroke="none" /></>,
  sun: <><circle cx="12" cy="12" r="4" /><path d="M12 3v2m0 14v2M3 12h2m14 0h2M5.6 5.6l1.4 1.4m10 10 1.4 1.4m0-12.8-1.4 1.4m-10 10-1.4 1.4" /></>,
} satisfies Record<string, ReactNode>;

export type SymbolName = keyof typeof symbols;

/** A simplified SF Symbol drawing. Size is the point size the Swift call uses. */
export function LocalSymbol({ name, size = 18 }: { name: SymbolName; size?: number }) {
  return (
    <svg aria-hidden="true" className="local-ui-symbol" width={size} height={size} viewBox="0 0 24 24"
      fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
      {symbols[name]}
    </svg>
  );
}

/** A small numbered circle used by the phone-link checklist ("N.circle"). */
export function StepDot({ n, done }: { n: number; done: boolean }) {
  if (done) return <LocalSymbol name="checkmark.circle.fill" size={15} />;
  return (
    <svg aria-hidden="true" className="local-ui-symbol" width={15} height={15} viewBox="0 0 24 24"
      fill="none" stroke="currentColor" strokeWidth="1.65">
      <circle cx="12" cy="12" r="9.2" />
      <text x="12" y="16" textAnchor="middle" fontSize="10.5" fontWeight="600" fill="currentColor" stroke="none">{n}</text>
    </svg>
  );
}
