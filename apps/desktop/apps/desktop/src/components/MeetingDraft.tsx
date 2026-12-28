import { useCallback, useEffect, useRef, useState } from "react";
import type { LocalMeetings } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import "../styles/live-capture.css";

/** A flush handle the parent pulls before it stops or leaves the recording. */
export type DraftFlush = { current: (() => Promise<void>) | null };

/** Autosaves the person's Markdown for one capture ID; a save can never land on another ID. */
export function MeetingDraftEditor({ draft, meetingId, flushRef }: {
  draft: NonNullable<LocalMeetings["draft"]>;
  meetingId: string;
  flushRef?: DraftFlush;
}) {
  const { t } = useLanguage();
  const [text, setText] = useState("");
  const [include, setInclude] = useState(false);
  const [ready, setReady] = useState(false);
  const [failed, setFailed] = useState(false);
  const [loadFailed, setLoadFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const value = useRef({ text: "", include: false, dirty: false });
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const chain = useRef<Promise<void>>(Promise.resolve());
  const mounted = useRef(true);

  const push = useCallback(async () => {
    if (!value.current.dirty) return;
    const snapshot = { text: value.current.text, include: value.current.include };
    const written = chain.current.then(async () => {
      await draft.save(meetingId, snapshot.text, snapshot.include);
      // Only the newest value keeps its dirty mark; an older save may have
      // raced a newer edit.
      if (value.current.text === snapshot.text && value.current.include === snapshot.include) {
        value.current.dirty = false;
      }
    });
    chain.current = written.catch(() => undefined);
    try {
      await written;
      if (mounted.current) setFailed(false);
    } catch {
      if (mounted.current) setFailed(true);
    }
  }, [draft, meetingId]);

  useEffect(() => {
    mounted.current = true;
    let current = true;
    setReady(false);
    setFailed(false);
    setLoadFailed(false);
    setText("");
    setInclude(false);
    value.current = { text: "", include: false, dirty: false };
    draft.read(meetingId).then((saved) => {
      if (!current || !mounted.current) return;
      setText(saved.text);
      setInclude(saved.includeInNotes);
      value.current = { text: saved.text, include: saved.includeInNotes, dirty: false };
      setReady(true);
    }, () => {
      if (current && mounted.current) setLoadFailed(true);
    });
    return () => { current = false; };
  }, [draft, meetingId, attempt]);

  const flush = useCallback(async () => {
    clearTimeout(timer.current);
    await chain.current;
    await push();
  }, [push]);

  useEffect(() => {
    if (flushRef) flushRef.current = () => flush();
    return () => { if (flushRef) flushRef.current = null; };
  }, [flush, flushRef]);

  // Leaving the draft (navigating away, a replaced session) still saves it.
  useEffect(() => () => {
    mounted.current = false;
    clearTimeout(timer.current);
    if (value.current.dirty) void draft.save(meetingId, value.current.text, value.current.include);
  }, [draft, meetingId]);

  const edit = (next: string) => {
    setText(next);
    value.current.text = next;
    value.current.dirty = true;
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void push(), 300);
  };
  const optIn = (next: boolean) => {
    setInclude(next);
    value.current.include = next;
    value.current.dirty = true;
    void push();
  };

  return (
    <div className="meeting-draft">
      <textarea className="meeting-draft-text" value={text} disabled={!ready} placeholder={t("meetingDraftPlaceholder")}
        aria-label={t("meetingDraftTitle")} onChange={(event) => edit(event.currentTarget.value)} />
      {loadFailed && (
        <small className="meeting-draft-issue" role="alert">
          {t("meetingDraftLoadError")}{" "}
          <button type="button" className="text-button" onClick={() => setAttempt((n) => n + 1)}>{t("meetingRetry")}</button>
        </small>
      )}
      {failed && <small className="meeting-draft-issue" role="alert">{t("meetingDraftError")}</small>}
      {(text.trim() || include) && <>
        <label className="meeting-draft-optin">
          <input type="checkbox" checked={include} disabled={!ready} onChange={(event) => optIn(event.currentTarget.checked)} />
          {" "}{t("meetingDraftInclude")}
        </label>
        <small className="meeting-draft-privacy">{t("meetingDraftPrivacy")}</small>
      </>}
    </div>
  );
}
