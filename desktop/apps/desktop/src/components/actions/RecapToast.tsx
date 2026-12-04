import { useEffect } from "react";
import type { RecapDoc } from "../../data/actionsApi";
import { useLanguage } from "../../strings/language";
import { ArcaPet } from "../ArcaPet";
import { Icon } from "../Icon";
import "../../styles/recap.css";

/** "Your weekly recap is ready": a small card at the bottom right. Watching opens the story; it fades after 12 seconds. */
export function RecapToast({ doc, onWatch, onDismiss }: { doc: RecapDoc; onWatch: () => void; onDismiss: () => void }) {
  const { t } = useLanguage();
  useEffect(() => { const timer = setTimeout(onDismiss, 12_000); return () => clearTimeout(timer); }, [doc.id, onDismiss]);
  const kind = t(doc.kind === "day" ? "recapKindDay" : doc.kind === "week" ? "recapKindWeek" : "recapKindMonth");
  return <div className="recap-toast-card" role="status">
    <span className="recap-toast-pet"><ArcaPet size="nav" /></span>
    <span className="recap-toast-text">{t("recapReadyToast").replace("{kind}", kind)}</span>
    <button type="button" className="recap-toast-watch" onClick={onWatch}>{t("recapWatch")}</button>
    <button type="button" className="recap-toast-x" aria-label={t("recapClose")} onClick={onDismiss}><Icon name="close" /></button>
  </div>;
}
