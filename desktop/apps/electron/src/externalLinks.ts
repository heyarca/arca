// The guard for renderer-driven external opens. shell.openExternal hands a
// URL to the operating system, where schemes like file: or custom protocol
// handlers launch local code; the renderer may only open web pages.

const ALLOWED_PROTOCOLS = new Set(["http:", "https:"]);

/// Returns the URL when it is a plain http(s) web address; otherwise throws.
/// The error text stays out of the renderer on purpose: IPC handlers answer
/// rejections without message content the webContents could read.
export function assertWebUrl(url: string): string {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error("openExternal refuses a URL that does not parse");
  }
  if (!ALLOWED_PROTOCOLS.has(parsed.protocol)) {
    throw new Error("openExternal only allows http and https URLs");
  }
  return parsed.toString();
}

// The destination policy of src-tauri links.rs (is_external_link), so the
// shell accepts exactly the destinations the Tauri opener accepts: no
// control/format characters, no whitespace or backslashes, well-formed
// percent-encoding, http(s)/mailto schemes only, and an authority without
// userinfo whose host passes the domain grammar.
export function isExternalLink(destination: string): boolean {
  if (/[\\\s]/.test(destination) || /[\p{Cc}\p{Cf}]/u.test(destination)) return false;
  if (/%(?![0-9A-Fa-f]{2})/.test(destination)) return false;
  let decoded: string;
  try {
    decoded = decodeURIComponent(destination);
  } catch {
    return false;
  }
  if (/[\p{Cc}\p{Cf}]/u.test(decoded)) return false;
  const schemeSplit = destination.split(":");
  if (schemeSplit.length < 2) return false;
  const scheme = schemeSplit[0] ?? "";
  const rest = destination.slice(scheme.length + 1);
  if (scheme.toLowerCase() === "mailto") {
    if (destination.includes("?") || destination.includes("#")) return false;
    return validEmail(decoded.slice(7));
  }
  if (scheme.toLowerCase() !== "http" && scheme.toLowerCase() !== "https") return false;
  const authority = rest.startsWith("//")
    ? (rest.slice(2).split(/[/?#]/)[0] ?? "")
    : "";
  if (authority === "" || authority.includes("@")) return false;
  try {
    const url = new URL(destination);
    if (url.username !== "" || url.password !== "") return false;
    const host = url.hostname;
    if (host.includes(":")) return true;
    return validDomain(host.endsWith(".") ? host.slice(0, -1) : host);
  } catch {
    return false;
  }
}

function validEmail(address: string): boolean {
  const at = address.indexOf("@");
  if (at === -1) return false;
  const local = address.slice(0, at);
  const host = address.slice(at + 1);
  if (local.length > 64 || address.length > 254 || !host.includes(".")) return false;
  return local.split(".").every((atom) =>
    atom !== "" && [...atom].every((ch) => /[A-Za-z0-9!#$&'*+/=_`{|}~.-]/.test(ch)),
  ) && validDomain(host);
}

function validDomain(host: string): boolean {
  return host.split(".").every((label) =>
    label.length >= 1 && label.length <= 63 && /[A-Za-z0-9]/.test(label[0] ?? "") &&
    /[A-Za-z0-9]/.test(label[label.length - 1] ?? "") &&
    [...label].every((ch) => /[A-Za-z0-9-]/.test(ch)),
  );
}
