import type { DesktopData, ProposedPlan } from "../data/contract";
import { useLanguage } from "../strings/language";
import { MarkdownContent } from "./MarkdownContent";
import "../styles/plan-card.css";

/** The plan the agent proposed in plan mode: run it as is, or edit it in the composer. */
export function PlanCard({ plan, data, onRun, onEdit }: {
  plan: ProposedPlan;
  data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;
  onRun: () => void;
  onEdit: () => void;
}) {
  const { t } = useLanguage();
  return <section className="plan-card" aria-label={t("planCardTitle")}>
    <header><span className="plan-card-badge">{t("planMode")}</span><h3>{t("planCardTitle")}</h3></header>
    <div className="plan-card-body"><MarkdownContent source={plan.markdown} variant="chat" data={data} /></div>
    <footer>
      <button type="button" className="button" onClick={onEdit}>{t("planEdit")}</button>
      <button type="button" className="button primary plan-card-run" onClick={onRun}>{t("planRun")}</button>
    </footer>
  </section>;
}
