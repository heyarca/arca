import type { RecapDoc } from "../../data/actionsApi";

export type ShareText = {
  title: string; line: string; footer: string;
  numbers: { value: string; label: string }[];
  person: string | null; project: string | null;
};

function wrap(ctx: CanvasRenderingContext2D, text: string, width: number): string[] {
  const lines: string[] = [];
  let current = "";
  for (const word of text.split(/(\s+)/)) {
    const next = current + word;
    if (ctx.measureText(next).width > width && current.trim()) { lines.push(current.trim()); current = word.trimStart(); } else current = next;
  }
  if (current.trim()) lines.push(current.trim());
  return lines;
}

/** Draws the recap as a 1080x1350 card. Returns the PNG, or null where canvas is not available. */
export async function recapImage(doc: RecapDoc, text: ShareText): Promise<Blob | null> {
  const canvas = document.createElement("canvas");
  canvas.width = 1080;
  canvas.height = 1350;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  const font = '"Satoshi", "Pretendard", system-ui, sans-serif';
  const gradient = ctx.createLinearGradient(0, 0, 1080, 1350);
  gradient.addColorStop(0, "#1f1712");
  gradient.addColorStop(1, "#171310");
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, 1080, 1350);
  ctx.fillStyle = "#e8572a";
  ctx.beginPath();
  ctx.arc(960, 120, 220, 0, Math.PI * 2);
  ctx.globalAlpha = 0.16;
  ctx.fill();
  ctx.globalAlpha = 1;
  ctx.textBaseline = "alphabetic";
  ctx.fillStyle = "#e8572a";
  ctx.font = `700 40px ${font}`;
  ctx.fillText("Arca", 96, 150);
  ctx.fillStyle = "#fff8f1";
  ctx.font = `700 76px ${font}`;
  let y = 290;
  for (const line of wrap(ctx, text.title, 880).slice(0, 2)) { ctx.fillText(line, 96, y); y += 92; }
  y += 40;
  text.numbers.slice(0, 3).forEach((n, i) => {
    const x = 96 + i * 300;
    ctx.fillStyle = "#fff8f1";
    ctx.font = `700 150px ${font}`;
    ctx.fillText(n.value, x, y + 120);
    ctx.fillStyle = "rgb(255 248 241 / 62%)";
    ctx.font = `500 34px ${font}`;
    ctx.fillText(n.label, x, y + 180);
  });
  y += 300;
  ctx.font = `500 40px ${font}`;
  ctx.fillStyle = "rgb(255 248 241 / 70%)";
  for (const row of [text.person, text.project].filter((v): v is string => Boolean(v))) { ctx.fillText(row, 96, y); y += 62; }
  y += 50;
  ctx.fillStyle = "#fff8f1";
  ctx.font = `600 58px ${font}`;
  for (const line of wrap(ctx, text.line, 880).slice(0, 4)) { ctx.fillText(line, 96, y); y += 76; }
  ctx.fillStyle = "rgb(255 248 241 / 45%)";
  ctx.font = `500 32px ${font}`;
  ctx.fillText(`${doc.start}${doc.end !== doc.start ? ` – ${doc.end}` : ""}  ·  ${text.footer}`, 96, 1260);
  return new Promise((resolve) => canvas.toBlob((blob) => resolve(blob), "image/png"));
}

/** Puts the image on the clipboard. Never posts anywhere. */
export async function copyRecapImage(blob: Blob): Promise<boolean> {
  try {
    if (!navigator.clipboard?.write || typeof ClipboardItem === "undefined") return false;
    await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
    return true;
  } catch { return false; }
}
