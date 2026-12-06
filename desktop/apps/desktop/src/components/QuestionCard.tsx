import { useState } from "react";
import type { ChatAnswers, PendingQuestion } from "../data/contract";
import { useLanguage } from "../strings/language";
import "../styles/question-card.css";

export function QuestionCard({ request, onAnswer, onDismiss }: {
  request: PendingQuestion;
  onAnswer: (answers: ChatAnswers) => Promise<void>;
  /** Sets the question aside; the agent goes on without an answer. */
  onDismiss?: () => Promise<void>;
}) {
  const { t } = useLanguage();
  const [draft, setDraft] = useState<ChatAnswers>(() => Object.fromEntries(request.questions.map(q =>
    [q.id, q.initialAnswer ?? (q.multiSelect ? [] : "")])));
  const [custom, setCustom] = useState<Record<string, boolean>>({});
  const [status, setStatus] = useState<"idle" | "saving" | "sent" | "error">("idle");
  const busy = status === "saving" || status === "sent";
  // The daemon's rule (questions.rs `valid`): text may be empty only when `required: false`;
  // a choice list may be empty unless `required: true`.
  const complete = request.questions.every(q => {
    const a = draft[q.id];
    return Array.isArray(a) ? a.length > 0 || q.required !== true : Boolean(a?.trim()) || q.required === false;
  });
  return <form className="chat-question" onSubmit={async event => {
    event.preventDefault();
    if (!complete || busy) return;
    setStatus("saving");
    try { await onAnswer(draft); setStatus("sent"); }
    catch { setStatus("error"); }
  }}>
    {request.questions.map(q => {
      const value = draft[q.id];
      const other = custom[q.id] ?? Boolean(q.initialAnswer || !q.options.length);
      return <fieldset key={q.id} disabled={busy}>
        <legend><small>{q.header}</small>{q.question}</legend>
        {q.options.map(option => {
          const wire = option.value ?? option.label;
          const selected = !other && (Array.isArray(value) ? value.includes(wire) : value === wire);
          return <label className="question-choice" key={wire}>
            <input type={q.multiSelect ? "checkbox" : "radio"} name={request.requestId + q.id}
              checked={selected} onChange={() => {
                setCustom(prev => ({ ...prev, [q.id]: false }));
                const list = Array.isArray(value) ? value : [];
                setDraft(prev => ({ ...prev, [q.id]: q.multiSelect ? (selected ? list.filter(v => v !== wire) : [...list, wire]) : wire }));
              }} />
            <span>{option.label}{option.description && option.description !== option.label && <small>{option.description}</small>}</span>
          </label>;
        })}
        {q.allowCustomAnswer !== false && <label className="question-custom">
          <span>{t("questionOther")}</span>
          <input type="text" value={other && typeof value === "string" ? value : ""} onChange={e => {
            setCustom(prev => ({ ...prev, [q.id]: true }));
            setDraft({ ...draft, [q.id]: e.currentTarget.value });
          }} />
        </label>}
      </fieldset>;
    })}
    {status === "error" && <p role="alert">{t("questionAnswerFailed")}</p>}
    <button type="submit" disabled={busy || !complete}>{t(status === "sent" ? "questionAnswered" : "questionSend")}</button>
    {onDismiss && <button type="button" className="question-dismiss" disabled={busy} onClick={async () => {
      setStatus("saving");
      try { await onDismiss(); setStatus("sent"); } catch { setStatus("error"); }
    }}>{t("questionDismiss")}</button>}
  </form>;
}
