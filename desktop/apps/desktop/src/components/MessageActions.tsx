import { useEffect, useState } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import "../styles/chat-runs.css";

/// Copy the whole message, and fork the conversation from a finished reply (T3 timeline actions).
export function MessageActions({ text, data, onFork }: { text: string; data: Pick<DesktopData, "copyMarkdownCode">; onFork?: () => Promise<void> }) {
  const { t } = useLanguage();
  const [copy, setCopy] = useState<"copied" | "clipboardUnavailable" | null>(null);
  const [forking, setForking] = useState(false);
  useEffect(() => {
    if (!copy) return;
    const timer = setTimeout(() => setCopy(null), 1800);
    return () => clearTimeout(timer);
  }, [copy]);
  return <div className="message-actions" role="group" aria-label={t("messageActions")}>
    <button type="button" title={t("copyMessage")} aria-label={t("copyMessage")} onClick={async () => {
      try { await data.copyMarkdownCode(text); setCopy("copied"); } catch { setCopy("clipboardUnavailable"); }
    }}>{t("copyCode")}</button>
    {onFork && <button type="button" title={t("forkFromHere")} aria-label={t("forkFromHere")} disabled={forking}
      onClick={async () => { setForking(true); try { await onFork(); } finally { setForking(false); } }}>{t("forkShort")}</button>}
    {copy && <small role="status">{t(copy)}</small>}
  </div>;
}
