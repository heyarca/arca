import { useState } from "react";
import type { ApprovalDecision, ChatApproval } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import "../styles/chat-runs.css";

const LABEL: Record<ApprovalDecision, StringKey> = {
  accept: "approvalAllowOnce", acceptForSession: "approvalAllowSession", acceptAlways: "approvalAllowAlways",
  decline: "approvalDecline", cancel: "approvalCancel",
};
const KIND: Record<string, StringKey> = {
  command: "approvalKindCommand", "file-read": "approvalKindRead", "file-change": "approvalKindChange",
  "mcp-elicitation": "approvalKindTool", permission: "approvalKindPermission",
};
/** What T3 offers when the request names no choices of its own. */
const DEFAULTS: ApprovalDecision[] = ["accept", "acceptForSession", "decline"];

/// A tool request that waits for a yes. Nothing is answered for the user: the agent stays paused
/// until one of these buttons is pressed (T3 PendingApprovalCard).
export function ChatApprovalCard({ approval, onRespond }: {
  approval: ChatApproval;
  onRespond: (decision: ApprovalDecision) => Promise<void>;
}) {
  const { t } = useLanguage();
  const [status, setStatus] = useState<"idle" | "saving" | "sent" | "error">("idle");
  const [why, setWhy] = useState(false);
  const options: ChatApproval["options"] = approval.options.length ? approval.options : DEFAULTS.map(decision => ({ decision }));
  const warning = approval.options.find(option => option.warning)?.warning;
  const busy = status === "saving" || status === "sent";
  const title = approval.appName || t(KIND[approval.kind] ?? "approvalKindRequest");
  return <section className="chat-approval" role="group" aria-label={t("approvalNeeded")}>
    <small>{approval.threadTitle ? t("approvalFrom").replace("{name}", approval.threadTitle) : t("approvalNeeded")}</small>
    <h3>{title}</h3>
    {approval.prompt && <pre className="chat-approval-detail">{approval.prompt}</pre>}
    {approval.reason && <p className="chat-approval-note">{approval.reason}</p>}
    {approval.fullAccessOverride && <>
      <button type="button" className="text-button" aria-expanded={why} onClick={() => setWhy(!why)}>{t("approvalWhy")}</button>
      {why && <p className="chat-approval-note">{t(approval.fullAccessOverride === "ask_rule" ? "approvalWhyAskRule" : "approvalWhyProviderCheck")}</p>}
    </>}
    {warning && <p className="chat-approval-note">{warning}</p>}
    <div className="chat-approval-actions">
      {options.map(option => <button key={option.decision} type="button" disabled={busy} data-tone={option.decision === "accept" ? "primary" : option.decision === "decline" ? "danger" : undefined}
        onClick={async () => {
          setStatus("saving");
          try { await onRespond(option.decision); setStatus("sent"); } catch { setStatus("error"); }
        }}>{option.label || t(LABEL[option.decision])}</button>)}
    </div>
    {status === "error" && <p role="alert" className="chat-approval-note">{t("questionAnswerFailed")}</p>}
  </section>;
}
