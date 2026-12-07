import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Icon } from "../components/Icon";
import type { DesktopData } from "../data/contract";
import type { LocalMeeting, LocalMeetings, MeetingRow, RecordingExport, RecordingText } from "../data/localMeetings";
import { copyRecordingNotes, copyRecordingTranscript, hasRecordingNotes, hasRecordingTranscript, recordingExport } from "../data/recordingTools";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/thread-list.css";
import "../styles/recording-tools.css";

type RecordingData = Pick<DesktopData, "copyMarkdownCode">;
export type RecordingMenuItem = { label: string; title?: string; disabled?: boolean; onSelect: () => void; danger?: boolean };
type Anchor = { x: number; y: number; target: HTMLElement; alignEnd?: boolean };
type Feedback = { key: StringKey; error?: boolean };

function useRecordingLabels() {
  const { t, lang } = useLanguage();
  return { t, lang, labels: { untitled: t("meetingUntitled"), summary: t("summary"), decisions: t("decisions"), promises: t("meetingPromises"), mic: t("meetingMic"), system: t("meetingSystem"), mixed: t("meetingSpeakerMixed"), numbered: t("meetingSpeakerNumbered") } };
}

function Notice({ feedback }: { feedback?: Feedback }) {
  const { t } = useLanguage();
  return feedback && <small className="recording-tools-notice" role={feedback.error ? "alert" : "status"}>{t(feedback.key)}</small>;
}

function Menu({ anchor, onClose, label, children }: { anchor: Anchor; onClose: () => void; label: string; children: ReactNode }) {
  const menu = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const node = menu.current;
    if (!node) return;
    const { width, height } = node.getBoundingClientRect();
    const x = anchor.alignEnd ? anchor.x - width : anchor.x;
    node.style.left = `${Math.max(8, Math.min(x, window.innerWidth - width - 8))}px`;
    node.style.top = `${Math.max(8, Math.min(anchor.y, window.innerHeight - height - 8))}px`;
  });
  useEffect(() => {
    menu.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const pointer = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node) && !anchor.target.contains(event.target as Node)) onClose();
    };
    window.addEventListener("pointerdown", pointer);
    window.addEventListener("resize", onClose);
    return () => { window.removeEventListener("pointerdown", pointer); window.removeEventListener("resize", onClose); };
  }, [anchor, onClose]);
  const keyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape" || event.key === "Tab") {
      if (event.key === "Escape") event.preventDefault();
      anchor.target.focus();
      onClose();
      return;
    }
    const items = [...(menu.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? [])];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    const keys: Record<string, number> = { Home: 0, End: items.length - 1, ArrowUp: (i + items.length - 1) % items.length, ArrowDown: (i + 1) % items.length };
    if (Object.hasOwn(keys, event.key)) { event.preventDefault(); items[keys[event.key]!]?.focus(); }
  };
  return createPortal(<div className="thread-menu recording-tools-menu" role="menu" aria-label={label} ref={menu} onKeyDown={keyDown}>{children}</div>, document.body);
}

function MenuItem({ label, title, disabled, danger, onSelect }: RecordingMenuItem) {
  return <button type="button" role="menuitem" title={title} data-danger={danger || undefined} tabIndex={-1} aria-disabled={disabled || undefined}
    onClick={() => { if (!disabled) onSelect(); }}>{label}</button>;
}

const below = (target: HTMLElement, alignEnd = false): Anchor => {
  const rect = target.getBoundingClientRect();
  return { x: alignEnd ? rect.right : rect.left, y: rect.bottom + 4, target, alignEnd };
};

function useTranscriptExport(api: LocalMeetings, onFeedback: (value: Feedback) => void) {
  const [busy, setBusy] = useState(false);
  const save = (request: RecordingExport | null) => {
    if (!request || !api.saveTranscript || busy) return;
    setBusy(true);
    void api.saveTranscript(request).then(result => {
      if (result === "saved") onFeedback({ key: "recordingToolsSaved" });
    }, () => onFeedback({ key: "recordingToolsExportFailed", error: true })).finally(() => setBusy(false));
  };
  return { save, busy };
}

function ShareGlyph() {
  return <svg aria-hidden="true" className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round"><path d="M8 9H5v12h14V9h-3m-4 5V2m-4 4 4-4 4 4" /></svg>;
}

export function RecordingDetailTools({ api, data, meeting, title, ask, summarize, redoSpeakers, children }: {
  api: LocalMeetings; data: RecordingData & Pick<DesktopData, "shareText">; meeting: LocalMeeting; title: string;
  ask?: ReactNode; summarize?: RecordingMenuItem; redoSpeakers?: RecordingMenuItem;
  children: (tools: { transcriptAction: ReactNode; feedback: ReactNode }) => ReactNode;
}) {
  const { t, lang, labels } = useRecordingLabels();
  const [menu, setMenu] = useState<{ kind: "notes" | "transcript"; anchor: Anchor }>();
  const [feedback, setFeedback] = useState<Feedback>();
  const { save, busy } = useTranscriptExport(api, setFeedback);
  const close = useCallback(() => setMenu(undefined), []);
  const noteCopy = hasRecordingNotes(meeting);
  const transcript = hasRecordingTranscript(meeting);
  const trigger = (kind: "notes" | "transcript", label: StringKey) =>
    <button type="button" className="swiftLib-round swiftLib-glass recording-tools-round" aria-label={t(label)}
      title={t(kind === "transcript" ? "recordingToolsShareTranscript" : label)} aria-haspopup="menu" aria-expanded={menu?.kind === kind}
      onClick={event => setMenu(menu?.kind === kind ? undefined : { kind, anchor: below(event.currentTarget, true) })}>
      {kind === "notes" ? <Icon name="more" /> : <ShareGlyph />}
    </button>;
  const run = (action: () => void) => () => {
    menu?.anchor.target.focus();
    close();
    setFeedback(undefined);
    action();
  };
  const copy = (text: string) => {
    void data.copyMarkdownCode(text).then(() => setFeedback({ key: "copied" }), () => setFeedback({ key: "clipboardUnavailable", error: true }));
  };
  return <>
    <header className="swiftLib-noteHeader recording-tools-header">
      <span className="swiftLib-titlePill swiftLib-glass" aria-hidden="true" title={title}><span>{title}</span></span>
      <div className="recording-tools-header-actions">
        {ask}
        {noteCopy && data.shareText && <button type="button" className="swiftLib-round swiftLib-glass recording-tools-round"
          aria-label={t("recordingToolsShare")} title={t("recordingToolsShare")} onClick={() => {
            setFeedback(undefined);
            void data.shareText!(copyRecordingNotes(meeting, labels, lang, "plain"))
              .catch(() => setFeedback({ key: "recordingToolsShareFailed", error: true }));
          }}><ShareGlyph /></button>}
        {(noteCopy || summarize || redoSpeakers) && trigger("notes", "recordingToolsNoteActions")}
      </div>
    </header>
    {children({ transcriptAction: transcript ? trigger("transcript", "recordingToolsTranscriptActions") : null, feedback: <Notice feedback={feedback} /> })}
    {menu?.kind === "notes" && <Menu anchor={menu.anchor} onClose={close} label={t("recordingToolsNoteActions")}>
      {noteCopy && <div role="group" aria-label={t("recordingToolsCopyNotes")}>
        <div className="recording-tools-menu-label" aria-hidden="true">{t("recordingToolsCopyNotes")}</div>
        <MenuItem label={t("recordingToolsCopySlack")} onSelect={run(() => copy(copyRecordingNotes(meeting, labels, lang, "slack")))} />
        <MenuItem label={t("recordingToolsCopyPlain")} onSelect={run(() => copy(copyRecordingNotes(meeting, labels, lang, "plain")))} />
        <MenuItem label={t("recordingToolsCopyMarkdown")} onSelect={run(() => copy(copyRecordingNotes(meeting, labels, lang, "markdown")))} />
      </div>}
      {noteCopy && (summarize || redoSpeakers) && <hr />}
      {summarize && <MenuItem {...summarize} onSelect={run(summarize.onSelect)} />}
      {redoSpeakers && <MenuItem {...redoSpeakers} onSelect={run(redoSpeakers.onSelect)} />}
    </Menu>}
    {menu?.kind === "transcript" && <Menu anchor={menu.anchor} onClose={close} label={t("recordingToolsShareTranscript")}>
      <MenuItem label={t("recordingToolsCopyTranscript")} onSelect={run(() => copy(copyRecordingTranscript(meeting, labels)))} />
      {api.saveTranscript && <>
        <MenuItem label={t("recordingToolsExportMarkdown")} disabled={busy} onSelect={run(() => save(recordingExport(meeting, { ...labels, untitled: title }, lang, "md")))} />
        <MenuItem label={t("recordingToolsExportText")} disabled={busy} onSelect={run(() => save(recordingExport(meeting, { ...labels, untitled: title }, lang, "txt")))} />
      </>}
    </Menu>}
  </>;
}

export function useRecordingRowTools(api: LocalMeetings, data: RecordingData, removed: (id: string) => void) {
  const [menu, setMenu] = useState<{ row: MeetingRow; anchor: Anchor }>();
  const [confirm, setConfirm] = useState<{ row: MeetingRow; anchor: Anchor }>();
  const [feedback, setFeedback] = useState<Feedback>();
  const close = useCallback(() => setMenu(undefined), []);
  const { save, busy } = useTranscriptExport(api, setFeedback);
  const enabled = !!(api.deleteRecording || api.recordingText);
  const rowProps = (row: MeetingRow) => enabled ? {
    "aria-haspopup": "menu" as const,
    onContextMenu: (event: React.MouseEvent<HTMLButtonElement>) => {
      event.preventDefault();
      const anchor = event.clientX || event.clientY ? { x: event.clientX, y: event.clientY, target: event.currentTarget } : below(event.currentTarget);
      setMenu({ row, anchor });
    },
    onKeyDown: (event: React.KeyboardEvent<HTMLButtonElement>) => {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      event.preventDefault();
      setMenu({ row, anchor: below(event.currentTarget) });
    },
  } : {};
  return { rowProps, overlay: <>
    {menu && <RowMenu key={menu.row.id} entry={menu} api={api} data={data} close={close}
      onFeedback={setFeedback} save={save} saving={busy} confirm={() => { close(); setFeedback(undefined); setConfirm(menu); }} />}
    {confirm && api.deleteRecording && <DeleteDialog entry={confirm} remove={api.deleteRecording}
      close={() => setConfirm(undefined)}
      onRemoved={(id, pending) => {
        removed(id);
        setConfirm(undefined);
        setFeedback(pending ? { key: "recordingToolsCleanupPending", error: true } : { key: "recordingToolsDeleted" });
      }} />}
    <Notice feedback={feedback} />
  </> };
}

type RowEntry = { row: MeetingRow; anchor: Anchor };
function RowMenu({ entry: { row, anchor }, api, data, close, confirm, onFeedback, save, saving }: {
  entry: RowEntry; api: LocalMeetings; data: RecordingData; close: () => void; confirm: () => void;
  onFeedback: (feedback: Feedback | undefined) => void; save: (request: RecordingExport | null) => void; saving: boolean;
}) {
  const { t, lang, labels } = useRecordingLabels();
  const [recording, setRecording] = useState<RecordingText>();
  const canCopy = !!api.recordingText;
  useEffect(() => {
    if (!canCopy || !api.recordingText) return;
    let active = true;
    void api.recordingText(row.id).then(value => { if (active) setRecording(value); }, () => {
      if (active) onFeedback({ key: "recordingToolsReadFailed", error: true });
    });
    return () => { active = false; };
  }, [api, canCopy, onFeedback, row.id]);
  const transcript = !!recording && hasRecordingTranscript(recording);
  const notes = !!recording && hasRecordingNotes(recording);
  const copy = (kind: "notes" | "transcript") => {
    if (!recording) return;
    const text = kind === "notes" && notes ? copyRecordingNotes(recording, labels, lang, "markdown") : copyRecordingTranscript(recording, labels);
    if (!text) return;
    anchor.target.focus();
    close();
    onFeedback(undefined);
    void data.copyMarkdownCode(text).then(() => onFeedback({ key: "copied" }), () => onFeedback({ key: "clipboardUnavailable", error: true }));
  };
  const exportText = (format: RecordingExport["format"]) => {
    if (!recording) return;
    anchor.target.focus();
    close();
    onFeedback(undefined);
    save(recordingExport(recording, { ...labels, untitled: row.title || labels.untitled }, lang, format));
  };
  return <Menu anchor={anchor} onClose={close} label={t("recordingToolsRowActions")}>
    {canCopy && <>
      <MenuItem label={t("recordingToolsCopyNotes")} disabled={!notes && !transcript} onSelect={() => copy("notes")} />
      <MenuItem label={t("recordingToolsCopyTranscript")} disabled={!transcript} onSelect={() => copy("transcript")} />
      {api.saveTranscript && <>
        <MenuItem label={t("recordingToolsExportMarkdown")} disabled={!transcript || saving} onSelect={() => exportText("md")} />
        <MenuItem label={t("recordingToolsExportText")} disabled={!transcript || saving} onSelect={() => exportText("txt")} />
      </>}
    </>}
    {canCopy && api.deleteRecording && <hr />}
    {api.deleteRecording && <MenuItem danger label={t("recordingToolsDelete")} onSelect={confirm} />}
  </Menu>;
}

function DeleteDialog({ entry, remove, close, onRemoved }: {
  entry: RowEntry; remove: NonNullable<LocalMeetings["deleteRecording"]>;
  close: () => void; onRemoved: (id: string, pending: boolean) => void;
}) {
  const { t } = useLanguage();
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const title = useId();
  const description = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<StringKey>();
  useEffect(() => { dialog.current?.showModal(); cancel.current?.focus(); }, []);
  const dismiss = () => {
    dialog.current?.close();
    entry.anchor.target.focus();
    close();
  };
  return <dialog className="recording-tools-delete" ref={dialog} aria-labelledby={title} aria-describedby={description}
    onCancel={event => { event.preventDefault(); if (!busy) dismiss(); }}>
    <h3 id={title}>{t("recordingToolsDeleteQuestion")}</h3>
    <p className="recording-tools-delete-name">{entry.row.title?.trim() || t("meetingUntitled")}</p>
    <p id={description}>{t("recordingToolsDeleteScope")}</p>
    {error && <p role="alert">{t(error)}</p>}
    <div className="recording-tools-actions">
      <button type="button" className="button" disabled={busy} ref={cancel} onClick={dismiss}>{t("cancel")}</button>
      <button type="button" className="button" data-danger disabled={busy} onClick={async () => {
        setBusy(true);
        setError(undefined);
        try {
          const result = await remove(entry.row.id);
          if (result !== "deleted" && result !== "cleanupPending") throw new Error("invalid deletion result");
          onRemoved(entry.row.id, result === "cleanupPending");
        } catch (error) {
          setError(error && typeof error === "object" && "message" in error && error.message === "a recording operation is in progress"
            ? "recordingToolsDeleteBusy" : "recordingToolsDeleteFailed");
        } finally { setBusy(false); }
      }}>{t("recordingToolsDelete")}</button>
    </div>
  </dialog>;
}
