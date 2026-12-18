import { Icon } from "../Icon";
import type { StepStatus, WorkflowStep } from "../../data/harness";
import { useLanguage } from "../../strings/language";
import { conditionalSteps, fixedSteps, stepStatusKey, workflowStepKey } from "./labels";

export function WorkflowGraph({ steps }: { steps: Map<WorkflowStep, StepStatus> }) {
  const { t } = useLanguage();
  const shown: WorkflowStep[] = [...fixedSteps, ...conditionalSteps.filter((step) => steps.has(step))];
  return (
    <ol className="workflow-graph" aria-label={t("workflow")}>
      {shown.map((step) => {
        const status = steps.get(step) ?? "pending";
        return (
          <li key={step} className="workflow-step" data-step={step} data-status={status}>
            <span className="workflow-mark" aria-hidden="true">
              {status === "succeeded" && <Icon name="check" />}
              {status === "failed" && <Icon name="close" />}
            </span>
            <span className="workflow-label">{t(workflowStepKey[step])}</span>
            <span className="visually-hidden">{t(stepStatusKey[status])}</span>
          </li>
        );
      })}
    </ol>
  );
}
