import type { ApprovalDecision, ApprovalSummary } from "../../data/harness";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { approvalStateKey } from "./labels";

export function ApprovalCard({ approval, onDecide, pendingDecision, notice }: {
  approval: ApprovalSummary;
  onDecide: (decision: ApprovalDecision) => void;
  pendingDecision: ApprovalDecision | null;
  notice: StringKey | null;
}) {
  const { t } = useLanguage();
  const { action } = approval;
  const decided = approval.state !== "pending" || pendingDecision !== null;
  return (
    <section className="card approval-card" aria-label={t("approvalRequested")}>
      <div className="card-heading">
        <h3>{t("approvalRequested")}</h3>
        {approval.state !== "pending" && <span className="badge">{t(approvalStateKey[approval.state])}</span>}
      </div>
      <dl className="metadata">
        <dt>{t("remote")}</dt><dd>{action.remote}</dd>
        <dt>{t("branch")}</dt><dd>{action.branch}</dd>
        <dt>{t("commit")}</dt><dd><code>{action.commit}</code></dd>
        {action.type === "draftPullRequest" && <><dt>{t("pullRequestTitle")}</dt><dd>{action.title}</dd></>}
      </dl>
      <div className="actions">
        <button type="button" className="button primary" disabled={decided} onClick={() => onDecide("approve")}>{t("approve")}</button>
        <button type="button" className="button" disabled={decided} onClick={() => onDecide("reject")}>{t("reject")}</button>
      </div>
      {notice && <p role="alert">{t(notice)}</p>}
    </section>
  );
}
