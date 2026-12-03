import { useState } from "react";
import type { DesktopData, ProposedPlan } from "../data/contract";
import { useLanguage } from "../strings/language";
import { MarkdownContent } from "./MarkdownContent";
import "../styles/chat-runs.css";

/** T3's wording for running a plan; recall skips messages that start with it. */
export const PLAN_PROMPT = "PLEASE IMPLEMENT THIS PLAN:\n";

/// The plan the agent proposed in Plan mode, waiting for a go. Running it sends the plan as the
/// next message and marks it done; typing instead keeps refining it.
export function PlanCard({ plan, data, onRun }: { plan: ProposedPlan; data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">; onRun: () => Promise<boolean> }) {
  const { t } = useLanguage();
  const [state, setState] = useState<"idle" | "running" | "error" | "copied">("idle");
  return <section className="chat-plan" aria-label={t("planProposed")}>
    <small>{t("planProposed")}</small>
    <div className="chat-plan-body"><MarkdownContent source={plan.markdown} variant="chat" data={data} /></div>
    <div className="chat-plan-actions">
      <button type="button" data-tone="primary" disabled={state === "running"} onClick={async () => {
        setState("running");
        setState((await onRun()) ? "idle" : "error");
      }}>{t("planRun")}</button>
      <button type="button" onClick={async () => { try { await data.copyMarkdownCode(plan.markdown); setState("copied"); } catch { setState("error"); } }}>{t("planCopy")}</button>
      {state === "copied" && <small role="status">{t("copied")}</small>}
      {state === "error" && <small role="alert">{t("planRunFailed")}</small>}
    </div>
    <p className="chat-approval-note">{t("planRefine")}</p>
  </section>;
}
