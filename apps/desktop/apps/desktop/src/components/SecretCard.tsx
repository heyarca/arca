import { useState } from "react";
import type { PendingSecret, SecretAnswer } from "../data/admin";
import { useLanguage } from "../strings/language";
import "../styles/settings-admin.css";

/** An agent asked for a key or a password. The value goes to the engine's secret store and never into the chat. */
export function SecretCard({ request, onAnswer, onOpenLink }: {
  request: PendingSecret;
  onAnswer: (answer: SecretAnswer) => Promise<void>;
  onOpenLink?: (url: string) => void | Promise<void>;
}) {
  const { t } = useLanguage();
  const fields = request.fields?.length ? request.fields : [{ name: "secret", label: request.label, placeholder: request.placeholder, secret: true }];
  const [values, setValues] = useState<Record<string, string>>({});
  const [status, setStatus] = useState<"idle" | "saving" | "done" | "error">("idle");
  const ready = fields.every(f => (values[f.name] ?? "").trim());
  const send = async (answer: SecretAnswer) => {
    setStatus("saving");
    try { await onAnswer(answer); setStatus("done"); setValues({}); } catch { setStatus("error"); }
  };
  if (status === "done") return <p className="sa-note" role="status">{t("saSecretSent")}</p>;
  return <form className="sa-secret" aria-label={request.label} onSubmit={event => {
    event.preventDefault();
    if (!ready || status === "saving") return;
    void send(request.fields?.length ? { type: "save", values: Object.fromEntries(fields.map(f => [f.name, values[f.name]!.trim()])) } : { type: "save", secret: values.secret!.trim() });
  }}>
    <h4>{request.label}</h4>
    {request.reason && <p>{request.reason}</p>}
    {request.url && onOpenLink && <button type="button" className="button" onClick={() => void onOpenLink(request.url!)}>{t("saSecretOpenPage")}</button>}
    {fields.map(f => <label key={f.name} className="sa-field">{request.fields?.length ? f.label : t("saSecretValue")}
      <input type={f.secret ? "password" : "text"} autoComplete="off" spellCheck={false} placeholder={f.placeholder ?? ""} value={values[f.name] ?? ""}
        onChange={event => setValues({ ...values, [f.name]: event.currentTarget.value })} /></label>)}
    <p>{t("saSecretNote")}</p>
    {status === "error" && <p className="sa-error" role="alert">{t("saSecretFailed")}</p>}
    <div className="sa-actions">
      <button type="submit" className="button primary" disabled={!ready || status === "saving"}>{t("saSecretSave")}</button>
      <button type="button" className="button" disabled={status === "saving"} onClick={() => void send({ type: "decline" })}>{t("saSecretDecline")}</button>
    </div>
  </form>;
}
