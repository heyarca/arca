// Chat color supplies the shared primary-action accent and a softened user bubble.
// Character color and semantic recording/status colors remain independent. The default id
// keeps the tokens.css values: the Arca key color and bubbleFor(#ff6000) = #fa995e.

export interface ChatSwatch { readonly id: string; readonly hex: string }

/** The Arca key color: the welcome halo and the default accent. */
export const ARCA_HEX = "#ff6000";
export const DEFAULT_COLOR_ID = "arca";
export const COLOR_STORAGE_KEY = "arcaChatColor";

export const SWATCHES: readonly ChatSwatch[] = [
  { id: "arca", hex: ARCA_HEX },
  { id: "cream", hex: "#fbf6e0" },
  { id: "sky", hex: "#cbe5fc" },
  { id: "slate", hex: "#9ab3c3" },
  { id: "black", hex: "#000000" },
  { id: "pine", hex: "#418e7a" },
  { id: "blush", hex: "#eac6dd" },
  { id: "lilac", hex: "#dac6f1" },
  { id: "rose", hex: "#daa9a8" },
  { id: "red", hex: "#df5448" },
  { id: "orange", hex: "#f0923c" },
  { id: "yellow", hex: "#f8d548" },
  { id: "green", hex: "#65c98f" },
  { id: "teal", hex: "#62d0d1" },
  { id: "blue", hex: "#4a8af7" },
  { id: "violet", hex: "#9a6df7" },
  { id: "pink", hex: "#ed77ac" },
  { id: "brown", hex: "#624524" },
];

type Rgb = readonly [number, number, number];

const parse = (hex: string): Rgb => {
  const n = Number.parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
const toHex = (rgb: Rgb) => `#${rgb.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;

function toHsl([r, g, b]: Rgb): Rgb {
  const [rn, gn, bn] = [r / 255, g / 255, b / 255];
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === rn ? (gn - bn) / d + (gn < bn ? 6 : 0) : max === gn ? (bn - rn) / d + 2 : (rn - gn) / d + 4;
  return [h / 6, s, l];
}

function fromHsl([h, s, l]: Rgb): Rgb {
  if (s === 0) return [l * 255, l * 255, l * 255];
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const channel = (t: number) => {
    const u = t < 0 ? t + 1 : t > 1 ? t - 1 : t;
    if (u < 1 / 6) return p + (q - p) * 6 * u;
    if (u < 1 / 2) return q;
    if (u < 2 / 3) return p + (q - p) * (2 / 3 - u) * 6;
    return p;
  };
  return [channel(h + 1 / 3) * 255, channel(h) * 255, channel(h - 1 / 3) * 255];
}

function luminance(hex: string) {
  const [r, g, b] = parse(hex).map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG 2.x contrast ratio between two #rrggbb colors. */
export function contrast(a: string, b: string) {
  const [la, lb] = [luminance(a), luminance(b)];
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

// Existing text colors provide readable ink on both the raw accent and softened bubble.
const DARK_INK = "#101113";
const LIGHT_INK = "#f4f5f7";

function inkFor(hex: string) {
  return contrast(hex, DARK_INK) >= contrast(hex, LIGHT_INK) ? DARK_INK : LIGHT_INK;
}

/**
 * The bubble the user sees: lighter and a touch less saturated, the way the reference softens
 * #f0923c into #f3b382. Very dark swatches (black, the dark brown) only lift a little and take
 * light ink, so they stay what was picked. Same in light and dark, like --userBubble.
 */
export function bubbleFor(hex: string) {
  const [h, s, l] = toHsl(parse(hex));
  const lift = l < 0.3 ? 0.12 : 0.35;
  const bg = toHex(fromHsl([h, s * 0.94, l + (1 - l) * lift]));
  return { bg, fg: inkFor(bg) };
}

// The hardest surfaces small accent text sits on: --surface3 in light and in dark.
const LIGHT_SURFACE = "#e8e9ed";
const DARK_SURFACE = "#353536";

/** The swatch as small text: same hue, moved just far enough to read at 4.5:1 on each appearance. */
export function accentTextFor(hex: string) {
  const [h, s, l] = toHsl(parse(hex));
  const reach = (surface: string, step: number) => {
    let text = hex;
    for (let i = 1; contrast(text, surface) < 4.5 && i <= 100; i += 1) {
      text = toHex(fromHsl([h, s, Math.min(1, Math.max(0, l + i * step))]));
    }
    return text;
  };
  return { light: reach(LIGHT_SURFACE, -0.01), dark: reach(DARK_SURFACE, 0.01) };
}

export function swatchById(id: string | null | undefined) {
  return SWATCHES.find((swatch) => swatch.id === id) ?? SWATCHES[0]!;
}

/** Applies the shared accent and bubble before paint; the default restores the CSS tokens. */
export function applyChatColor(id: string | null | undefined, root: HTMLElement = document.documentElement) {
  const swatch = swatchById(id);
  if (swatch.id === DEFAULT_COLOR_ID) {
    for (const name of ["--userBubble", "--userInk", "--accent", "--accentText", "--onAccent", "--onAccentFilter"]) root.style.removeProperty(name);
    delete root.dataset.chatColor;
    delete root.dataset.chatInk;
    return;
  }
  const { bg, fg } = bubbleFor(swatch.hex);
  root.style.setProperty("--userBubble", bg);
  root.style.setProperty("--userInk", fg);
  const onAccent = inkFor(swatch.hex);
  root.style.setProperty("--accent", swatch.hex);
  const text = accentTextFor(swatch.hex);
  // tokens.css sets color-scheme per appearance, so light-dark() follows it.
  root.style.setProperty("--accentText", `light-dark(${text.light}, ${text.dark})`);
  root.style.setProperty("--onAccent", onAccent);
  root.style.setProperty("--onAccentFilter", onAccent === LIGHT_INK ? "brightness(0) invert(1)" : "brightness(0)");
  root.dataset.chatColor = swatch.id;
  root.dataset.chatInk = fg === LIGHT_INK ? "light" : "dark";
}

export function readChatColor() {
  try {
    return swatchById(localStorage.getItem(COLOR_STORAGE_KEY)).id;
  } catch {
    return DEFAULT_COLOR_ID;
  }
}

export function writeChatColor(id: string) {
  try {
    localStorage.setItem(COLOR_STORAGE_KEY, id);
  } catch {
    // Storage can be unavailable; the choice then lasts for this session only.
  }
}
