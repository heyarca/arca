import { ArcaPet } from "../components/ArcaPet";
import { useLanguage } from "../strings/language";
import "../styles/insights.css";

// Marketplace: there is no catalog source in the desktop data contract yet, so this is an honest
// empty state with no buttons. It becomes a list once a skills/agents catalog is wired.
export function Marketplace() {
  const { t } = useLanguage();
  return (
    <div className="insights">
      <header className="insights-header"><h1>{t("marketplace")}</h1></header>
      <div className="insights-empty"><ArcaPet size="empty" /><h2>{t("marketplaceEmpty")}</h2><p>{t("marketplaceEmptyDetail")}</p></div>
    </div>
  );
}
