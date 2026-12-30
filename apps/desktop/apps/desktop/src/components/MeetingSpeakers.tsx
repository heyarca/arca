import { useEffect, useRef, useState } from "react";
import type { LocalMeetings, MeetingSpeaker, MeetingSpeakers } from "../data/localMeetings";
import type { StringKey, Translate } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import "../styles/meeting-speakers.css";

export function speakerLabel(speaker: MeetingSpeaker | undefined, channel: string | null, t: Translate) {
  if (speaker?.name) return speaker.name;
  if (speaker?.number != null) return t("meetingSpeakerNumbered").replace("{number}", String(speaker.number));
  if (speaker?.fallback === "microphone" || (!speaker && (channel === "mic" || channel === "microphone"))) return t("meetingMic");
  if (speaker?.fallback === "system" || (!speaker && (channel === "system" || channel === "systemAudio"))) return t("meetingSystem");
  return t("meetingSpeakerMixed");
}

export function SpeakerLabel({ speaker, channel, onEdit }: {
  speaker?: MeetingSpeaker;
  channel: string | null;
  onEdit?: () => void;
}) {
  const { t } = useLanguage();
  const name = speakerLabel(speaker, channel, t);
  const label = speaker?.uncertain ? t("meetingSpeakerUncertain").replace("{name}", name) : name;
  return onEdit ? <button type="button" className="swiftLib-segmentName meeting-speaker-name" aria-haspopup="dialog"
    aria-label={t("meetingSpeakerEdit").replace("{name}", label)} onClick={onEdit}>{label}</button>
    : <span className="swiftLib-segmentName">{label}</span>;
}

type Editor = { speaker: MeetingSpeaker; revision: string; line?: number };

export function useSpeakerControls(api: LocalMeetings, id: string, view: MeetingSpeakers | null | undefined, refresh: () => void) {
  const { t } = useLanguage();
  const [editing, setEditing] = useState<Editor | null>(null);
  const [splitting, setSplitting] = useState(false);
  const [notice, setNotice] = useState<{ key: StringKey; count?: number; error?: boolean }>();
  const count = new Set(view?.turns.filter((speaker) => !speaker.uncertain && !speaker.correctedFrom && (!speaker.id.startsWith("source:") || speaker.name)).map((speaker) => speaker.id)).size;
  const missing = view?.resplit === "noAudio" ? "meetingSpeakerNoAudio"
    : view?.resplit === "noEngine" ? "meetingSpeakerNoEngine"
    : view?.resplit === "processing" ? "meetingSpeakerProcessing" : null;
  const edit = (speaker: MeetingSpeaker, line: number) => {
    // A guess belongs to its own line. Renaming its source would also name every other unassigned line.
    const single = speaker.uncertain || speaker.correctedFrom;
    if (view?.editable && !splitting && (single ? api.correctSpeakerLine : api.renameSpeaker)) {
      setEditing({ speaker, revision: view.revision, line: single ? line : undefined });
    }
  };
  async function split() {
    if (!view || !api.resplitSpeakers) return;
    setSplitting(true);
    setNotice(undefined);
    try {
      const result = await api.resplitSpeakers(id, view.revision);
      if (result.status === "split") {
        refresh();
        setNotice({ key: result.count === 1 ? "meetingSpeakerSplitOne" : "meetingSpeakerSplitMany", count: result.count });
      } else if (result.status === "noVoices") {
        setNotice({ key: "meetingSpeakerNoVoices" });
      } else {
        setNotice({ key: "meetingSpeakerConflict", error: true });
      }
    } catch {
      setNotice({ key: "meetingSpeakerSplitFailed", error: true });
      refresh();
    } finally {
      setSplitting(false);
    }
  }
  const redo = api.resplitSpeakers && view?.turns.length ? {
    label: t(splitting ? "meetingSpeakerSplitting" : "meetingSpeakerRedo"),
    title: missing ? t(missing) : undefined,
    disabled: splitting || !!editing || view.resplit !== "ready",
    onSelect: () => { void split(); },
  } : undefined;
  return {
    redo,
    canEdit: !!view?.editable && !!api.renameSpeaker && !splitting,
    edit,
    header: view?.turns.length ? <>
      {(count > 0 || (redo && !missing)) && <div className="meeting-speaker-header">
        {count > 0 && <span>{t(count === 1 ? "libraryUiSpeakerCountOne" : "libraryUiSpeakerCount").replace("{count}", String(count))}</span>}
        {redo && !missing && <button type="button" className="meeting-speaker-redo" disabled={redo.disabled}
          onClick={redo.onSelect}>{redo.label}</button>}
      </div>}
      {notice && <p className="meeting-speaker-feedback" role={notice.error ? "alert" : "status"}>
        {t(notice.key).replace("{count}", String(notice.count ?? ""))}
      </p>}
    </> : null,
    dialog: editing && api.renameSpeaker ? <SpeakerDialog editor={editing} onClose={() => setEditing(null)}
      save={async (name, mine) => {
        const { speaker, revision, line } = editing;
        if (line !== undefined) await api.correctSpeakerLine!(id, revision, line, speaker.id, name || null);
        else if (mine) await api.renameSpeaker!(id, revision, speaker.id, "", true);
        else await api.renameSpeaker!(id, revision, speaker.id, name);
        refresh();
      }} /> : null,
  };
}

function SpeakerDialog({ editor, onClose, save }: { editor: Editor; onClose: () => void; save: (name: string, mine?: true) => Promise<void> }) {
  const { t } = useLanguage();
  const modal = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [name, setName] = useState(editor.speaker.name ?? "");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => { modal.current?.showModal(); input.current?.select(); }, []);
  async function submit(value: string, mine?: true) {
    setBusy(true);
    setFailed(false);
    try {
      await save(value, mine);
      modal.current?.close();
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  }
  return <dialog ref={modal} className="dialog dialog-form" aria-label={t("meetingSpeakerEditTitle")} onClose={onClose}
    onCancel={(event) => { if (busy) event.preventDefault(); }}>
    <form onSubmit={(event) => { event.preventDefault(); if (!busy && name.trim()) void submit(name.trim()); }}>
      <h3>{t("meetingSpeakerEditTitle")}</h3>
      <label>{t("meetingSpeakerName")}
        <input ref={input} value={name} placeholder={speakerLabel(editor.speaker, null, t)} autoComplete="off" maxLength={120}
          onChange={(event) => setName(event.currentTarget.value)} disabled={busy} />
      </label>
      {editor.line !== undefined && <p>{t("meetingSpeakerLineOnly")}</p>}
      {editor.line === undefined && !editor.speaker.id.startsWith("source:") && <button type="button" className="button" disabled={busy}
        onClick={() => void submit("", true)}>{t("meetingSpeakerMine")}</button>}
      {failed && <p role="alert">{t("meetingSpeakerSaveFailed")}</p>}
      <div className="dialog-actions">
        {(editor.line === undefined ? editor.speaker.edited : editor.speaker.correctedFrom) && <button type="button" className="button" disabled={busy} onClick={() => void submit("")}>{t("meetingSpeakerReset")}</button>}
        <button type="button" className="button" disabled={busy} onClick={() => modal.current?.close()}>{t("cancel")}</button>
        <button type="submit" className="button primary" disabled={busy || !name.trim()}>{t("meetingSpeakerSave")}</button>
      </div>
    </form>
  </dialog>;
}
