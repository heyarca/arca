// Interface size, code size, terminal size, the two font families and the motion switch. Saved on
// this Mac (per window profile, like the color choices) and applied before the first paint.
// Interface size is a zoom of the whole page; code size and families are CSS variables the styles read
// (`--mono`, `--font`, `--code-size`), the zoom is CSS `zoom` on the root; terminal values are read when a terminal opens.

export type Typography = {
  /** Window zoom as a percent: 90, 100, 110 or 125. */
  zoom: number;
  /** Size of code in messages, diffs and files, in px. */
  codeSize: number;
  terminalSize: number;
  family: "arca" | "system";
  codeFamily: "system" | "sfmono" | "menlo" | "monaco";
  motion: "system" | "reduced";
};
export const TYPOGRAPHY_KEY = "arcaTypography";
export const DEFAULT_TYPOGRAPHY: Typography = { zoom: 100, codeSize: 12.5, terminalSize: 12.5, family: "arca", codeFamily: "system", motion: "system" };
export const ZOOMS = [90, 100, 110, 125] as const;
export const CODE_SIZES = [11, 12, 12.5, 13, 14, 16] as const;

const FAMILY = { arca: '"Satoshi", "Pretendard", system-ui, sans-serif', system: '-apple-system, "SF Pro Text", "Apple SD Gothic Neo", "Pretendard", system-ui, sans-serif' };
const CODE_FAMILY: Record<Typography["codeFamily"], string> = {
  system: "ui-monospace, SFMono-Regular, Menlo, monospace",
  sfmono: '"SF Mono", SFMono-Regular, ui-monospace, Menlo, monospace',
  menlo: "Menlo, ui-monospace, monospace",
  monaco: "Monaco, Menlo, ui-monospace, monospace",
};

const pick = <T,>(value: unknown, allowed: readonly T[], fallback: T): T => (allowed as readonly unknown[]).includes(value) ? value as T : fallback;

/** A stored value read back safely: anything unknown falls back to its default. */
export function readTypography(raw: string | null): Typography {
  let value: Record<string, unknown> = {};
  try { const parsed: unknown = JSON.parse(raw ?? "null"); if (parsed && typeof parsed === "object") value = parsed as Record<string, unknown>; } catch { /* defaults */ }
  const d = DEFAULT_TYPOGRAPHY;
  return {
    zoom: pick(value.zoom, ZOOMS, d.zoom), codeSize: pick(value.codeSize, CODE_SIZES, d.codeSize), terminalSize: pick(value.terminalSize, CODE_SIZES, d.terminalSize),
    family: pick(value.family, ["arca", "system"] as const, d.family), codeFamily: pick(value.codeFamily, ["system", "sfmono", "menlo", "monaco"] as const, d.codeFamily),
    motion: pick(value.motion, ["system", "reduced"] as const, d.motion),
  };
}
export function loadTypography(): Typography {
  try { return readTypography(localStorage.getItem(TYPOGRAPHY_KEY)); } catch { return DEFAULT_TYPOGRAPHY; }
}
export function saveTypography(value: Typography): void {
  try { localStorage.setItem(TYPOGRAPHY_KEY, JSON.stringify(value)); } catch { /* applies until the window closes */ }
}

/** The terminal's font options, read each time a terminal opens. */
export function terminalFont(value: Typography = loadTypography()): { fontFamily: string; fontSize: number } {
  return { fontFamily: CODE_FAMILY[value.codeFamily], fontSize: value.terminalSize };
}

export function applyTypography(value: Typography, root: HTMLElement = document.documentElement): void {
  const d = DEFAULT_TYPOGRAPHY;
  const set = (name: string, v: string | null) => v === null ? root.style.removeProperty(name) : root.style.setProperty(name, v);
  set("--font", value.family === d.family ? null : FAMILY[value.family]);
  set("--mono", value.codeFamily === d.codeFamily ? null : CODE_FAMILY[value.codeFamily]);
  set("--code-size", value.codeSize === d.codeSize ? null : `${value.codeSize}px`);
  root.style.zoom = value.zoom === d.zoom ? "" : String(value.zoom / 100);
  if (value.motion === "reduced") root.dataset.motion = "reduced"; else delete root.dataset.motion;
}
