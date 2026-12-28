import type { MarkdownLinkTarget } from "./types.js";

// Both Node and the WebView provide the WHATWG URL API. The core does not need DOM types.
declare const URL: new (value: string) => { hostname: string; username: string; password: string };

const rejected = { kind: "rejected" } as const;
const controls = /[\p{Cc}\p{Cf}]/u;
const domainLabel = "[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?";
const hostname = new RegExp(`^${domainLabel}(?:\\.${domainLabel})*\\.?$`, "i");
const emailHost = new RegExp(`^${domainLabel}(?:\\.${domainLabel})+$`, "i");
const emailAtom = "[a-z0-9!#$&'*+/=^_`{|}~+-]+";
const emailLocal = new RegExp(`^${emailAtom}(?:\\.${emailAtom})*$`, "i");

/** Validate a destination after Markdown escape, entity, and reference resolution. */
export function validateMarkdownLink(destination: string): MarkdownLinkTarget {
  if (controls.test(destination) || /\s/u.test(destination) || destination.includes("\\")) return rejected;
  // Decode only percent octets for validation. Do not change how the destination navigates.
  let decoded: string;
  try {
    decoded = decodeURIComponent(destination);
  } catch {
    return rejected;
  }
  if (controls.test(decoded)) return rejected;
  if (/^mailto:/i.test(destination)) {
    const address = decoded.slice(7);
    const [local, host, extra] = address.split("@");
    if (!local || !host || extra !== undefined || local.length > 64 || address.length > 254 ||
        /[?#]/.test(destination) || !emailLocal.test(local) || !emailHost.test(host)) return rejected;
    return { kind: "external", url: destination };
  }
  const authority = /^https?:\/\/([^/?#]+)/i.exec(destination)?.[1];
  if (!authority || authority.includes("@")) return rejected;
  try {
    const url = new URL(destination);
    if (url.username || url.password ||
        !(url.hostname.startsWith("[") || (url.hostname.length <= 254 && hostname.test(url.hostname)))) return rejected;
    return { kind: "external", url: destination };
  } catch {
    return rejected;
  }
}

/** A destination that names a Markdown file: an absolute, ./ or bare relative path ending in .md. */
export function markdownFilePath(destination: string): string | null {
  const path = destination.replace(/#.*$/, "");
  if (controls.test(path) || /^[a-z][a-z0-9+.-]*:/i.test(path) || path.includes("\\")) return null;
  return /\.(md|markdown)$/i.test(path) ? path : null;
}

/** A link's destination that names any file by its full path, the way an agent cites one it made or
 *  changed: one with an extension, or one in a folder (`/repo/Makefile`). The line it may add (`:12`,
 *  `#L12`) comes back as `#L12`. */
export function fullFilePath(destination: string): string | null {
  const found = /^(\/[^/](?:.*?\.[a-z0-9]{1,10}|.*?\/[^/?#]*?[^/?#:]))(?:(?::|#L)(\d+)(?:[:C-]L?\d+)*)?$/i.exec(destination);
  if (!found || controls.test(destination) || destination.includes("\\")) return null;
  let path = found[1]!;
  try { path = decodeURIComponent(path); } catch { /* a name with a plain % in it */ }
  return controls.test(path) ? null : found[2] ? `${path}#L${found[2]}` : path;
}
