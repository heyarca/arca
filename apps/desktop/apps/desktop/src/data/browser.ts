import { commands } from "../bindings";
import type { DesktopError_Serialize } from "../bindings";
import { errorKind } from "./contract";
import type { StringKey } from "../strings/catalog";

export type BrowserOpenError = DesktopError_Serialize;

export interface BrowserData {
  openUrl(url: string): Promise<void>;
}

async function unwrap<T, E>(promise: Promise<{ status: "ok"; data: T } | { status: "error"; error: E }>): Promise<T> {
  const result = await promise;
  if (result.status === "error") throw result.error;
  return result.data;
}

export const browserData: BrowserData = {
  openUrl: async (url) => { await unwrap<null, BrowserOpenError>(commands.browserOpenUrl(url)); },
};

export function browserIssue(error: unknown): StringKey {
  return errorKind(error) === "invalidLink" ? "invalidLink" : "browserUi.windowError";
}
