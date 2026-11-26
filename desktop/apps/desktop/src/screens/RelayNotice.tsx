import { errorKind } from "../data/contract";
import { locale } from "../strings/catalog";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

const labels: Partial<Record<string, StringKey>> = {
  invalidToken: "revoked", wrongAccount: "wrongAccount", publicRepository: "publicRepoNotAllowed",
  directoryLimit: "relayDirectoryLimit", notConfigured: "relayNotConfigured", stale: "relayStale",
  rateLimited: "relayRateLimited", openBrowser: "githubBrowserError", openExternalLink: "githubBrowserError",
  offline: "offline", deviceFlowExpired: "githubAuthorizationExpired", deviceFlowDenied: "githubAuthorizationDenied",
};

export function useRelayNotice(error: unknown, fallback: StringKey = "syncError") {
  const { lang, t } = useLanguage();
  const kind = errorKind(error);
  if (kind === "rateLimited" && typeof error === "object" && error && "retryAfterSeconds" in error &&
      typeof error.retryAfterSeconds === "number") {
    const seconds = new Intl.NumberFormat(locale[lang]).format(error.retryAfterSeconds);
    return t("relayRetryAfter").replace("{seconds}", seconds);
  }
  return t(typeof kind === "string" ? labels[kind] ?? fallback : fallback);
}
