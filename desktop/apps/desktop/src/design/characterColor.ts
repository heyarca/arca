// Character color: the Arca character can take any of the 18 chat swatches, independently of the
// chat color. The default keeps the art exactly as drawn. Any other swatch is a gradient map over
// the body's own luminance (so the matte shading survives) with the white face laid on top
// untouched. The map is an SVG filter, so a saved color is right on the first paint.
import { swatchById } from "./chatColor";

export const CHARACTER_STORAGE_KEY = "arcaCharacterColor";
export const DEFAULT_CHARACTER_ID = "arca";

export const characterHue = (id: string) => swatchById(id).hex;

// Body luminance of arca-character-body.png (Rec. 709 on sRGB values): median of the opaque pixels.
const BODY_MID = 0.4264;
const STOPS = 16;

function hsl(hex: string): [number, number, number] {
  const n = Number.parseInt(hex.slice(1), 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => v / 255) as [number, number, number];
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h / 6, s, l];
}

function rgb(h: number, s: number, l: number): [number, number, number] {
  if (s === 0) return [l, l, l];
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const channel = (t: number) => {
    const u = t < 0 ? t + 1 : t > 1 ? t - 1 : t;
    if (u < 1 / 6) return p + (q - p) * 6 * u;
    if (u < 1 / 2) return q;
    if (u < 2 / 3) return p + (q - p) * (2 / 3 - u) * 6;
    return p;
  };
  return [channel(h + 1 / 3), channel(h), channel(h - 1 / 3)];
}

/**
 * The feComponentTransfer tables for one swatch: input is body luminance, output keeps the
 * swatch's hue and lightness with the body's shading around it. Very light swatches stop at
 * lightness .74 and lose some saturation, so the white face still reads on cream, sky or blush;
 * very dark ones start at .16, so black keeps its form instead of going flat.
 */
export function characterTables(hex: string) {
  const [h, s, l] = hsl(hex);
  const base = Math.min(Math.max(l, 0.16), 0.74);
  const sat = s * (l > 0.74 ? 0.55 : 1);
  const channels: [number[], number[], number[]] = [[], [], []];
  for (let i = 0; i < STOPS; i++) {
    const offset = i / (STOPS - 1) - BODY_MID;
    const light = Math.min(Math.max(base + offset * 1.25, 0.03), 0.97);
    const shadowSat = Math.min(1, sat * (1 - Math.max(0, -offset)));
    rgb(h, shadowSat, light).forEach((value, c) => channels[c]!.push(value));
  }
  const [r, g, b] = channels.map((values) => values.map((v) => v.toFixed(4)).join(" ")) as [string, string, string];
  return { r, g, b };
}

export function readCharacterColor() {
  try {
    return swatchById(localStorage.getItem(CHARACTER_STORAGE_KEY)).id;
  } catch {
    return DEFAULT_CHARACTER_ID;
  }
}

export function writeCharacterColor(id: string) {
  try {
    localStorage.setItem(CHARACTER_STORAGE_KEY, id);
  } catch {
    // Storage can be unavailable; the choice then lasts for this session only.
  }
}
