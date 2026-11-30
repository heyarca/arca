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
