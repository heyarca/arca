import { useId, useState } from "react";
import type { VoiceAnswer, VoiceQuestion as Question } from "../data/localMeetings";
import { useLanguage } from "../strings/language";

/** Whose voice one numbered speaker is. The answer also says who made that voice's promises. */
export function VoiceQuestion({ question, revision, answer, refresh, settling, showLine }: {
  question: Question;
  revision: string;
  answer: (input: VoiceAnswer) => Promise<boolean>;
  refresh: () => void;
  settling: boolean;
  /** Opens the transcript at something this voice said. */
  showLine: (segment: number) => void;
}) {
  const { t } = useLanguage();
  const title = useId();
  const [typing, type] = useState(false);
  const [name, setName] = useState("");
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const busy = saving || settling;
  const { speakerId, number, segment, quote, candidates } = question;
  async function save(input: VoiceAnswer) {
    if (busy) return;
    setSaving(true);
    setFailed(false);
    try { if (!await answer(input)) setFailed(true); } catch { setFailed(true); }
    finally { refresh(); setSaving(false); }
  }
  const named = (value: string) => void save({ answer: "named", revision, speakerId, name: value });
  return <section className="swiftLib-card ownership-question" aria-labelledby={title} aria-busy={busy}>
    <header><h3 id={title}>{number == null ? t("voiceQuestionPlain") : t("voiceQuestion").replace("{number}", String(number))}</h3></header>
    <div className="ownership-row voice-question">
      <button type="button" className="ownership-said" onClick={() => showLine(segment)}><q>{quote}</q></button>
      {typing ? <form onSubmit={event => { event.preventDefault(); if (name.trim()) named(name.trim()); }}>
        <input autoFocus aria-label={t("voiceQuestionName")} placeholder={t("voiceQuestionName")} maxLength={120} autoComplete="off"
          value={name} onChange={event => setName(event.target.value)} onKeyDown={event => { if (event.key === "Escape") type(false); }} />
        <button type="submit" disabled={busy || !name.trim()}>{t("ownershipSave")}</button>
        <button type="button" disabled={busy} onClick={() => type(false)}>{t("cancel")}</button>
      </form> : <div>
        {candidates.slice(0, 4).map(person => <button type="button" key={person} disabled={busy} onClick={() => named(person)}>{person}</button>)}
        <button type="button" disabled={busy} onClick={() => { setName(""); type(true); }}>{t("voiceQuestionType")}</button>
        <button type="button" disabled={busy} onClick={() => void save({ answer: "me", revision, speakerId })}>{t("voiceQuestionMe")}</button>
        <button type="button" disabled={busy} onClick={() => void save({ answer: "unknown", revision, speakerId })}>{t("voiceQuestionUnknown")}</button>
      </div>}
    </div>
    {failed && <p role="alert">{t("ownershipFailed")}</p>}
  </section>;
}
