import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { DesktopData } from "../data/contract";
import type { LocalMeeting, LocalMeetings, MeetingRow, RecordingText } from "../data/localMeetings";
import { copyRecordingNotes, copyRecordingTranscript, hasRecordingNotes, hasRecordingTranscript, recordingExport } from "../data/recordingTools";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/recording-tools.css";

type RecordingData = Pick<DesktopData, "copyMarkdownCode">;
export type RecordingMenuItem = { label: string; title?: string; disabled?: boolean; onSelect: () => void; danger?: boolean };
type Anchor = { x: number; y: number; target: HTMLElement };
type Feedback = { key: StringKey; error?: boolean };

function useRecordingLabels() {
  const { t, lang } = useLanguage();
  return { t, lang, labels: { untitled: t("meetingUntitled"), summary: t("summary"), decisions: t("decisions"), promises: t("meetingPromises"), me: t("me"), other: t("other"), numbered: t("meetingSpeakerNumbered") } };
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
    node.style.left = `${Math.max(8, Math.min(anchor.x, window.innerWidth - width - 8))}px`;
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

const below = (target: HTMLElement): Anchor => {
  const rect = target.getBoundingClientRect();
  return { x: rect.left, y: rect.bottom + 4, target };
};

export function RecordingDetailTools({ api, data, meeting, ask, summarize }: {
  api: LocalMeetings; data: RecordingData; meeting: LocalMeeting; ask?: ReactNode; summarize?: RecordingMenuItem;
}) {
  const { t, lang, labels } = useRecordingLabels();
  const [menu, setMenu] = useState<{ kind: "notes" | "transcript"; anchor: Anchor }>();
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<Feedback>();
  const close = useCallback(() => setMenu(undefined), []);
  const noteCopy = hasRecordingNotes(meeting);
  const transcript = hasRecordingTranscript(meeting);
  if (!ask && !noteCopy && !transcript && !summarize) return null;
  const trigger = (kind: "notes" | "transcript", label: StringKey) =>
    <button type="button" className="button" aria-haspopup="menu" aria-expanded={menu?.kind === kind}
      onClick={event => setMenu(menu?.kind === kind ? undefined : { kind, anchor: below(event.currentTarget) })}>{t(label)}</button>;
  const run = (action: () => void) => () => {
    menu?.anchor.target.focus();
    close();
    setFeedback(undefined);
    action();
  };
  const copy = (text: string) => {
    void data.copyMarkdownCode(text).then(() => setFeedback({ key: "copied" }), () => setFeedback({ key: "clipboardUnavailable", error: true }));
  };
  const save = (format: "md" | "txt") => {
    const request = recordingExport(meeting, labels, lang, format);
    if (!request || !api.saveTranscript) return;
    setBusy(true);
    void api.saveTranscript(request).then(result => {
      if (result === "saved") setFeedback({ key: "recordingToolsSaved" });
    }, () => setFeedback({ key: "recordingToolsExportFailed", error: true })).finally(() => setBusy(false));
  };
  return <>
    <div className="recording-tools-actions">
      {ask}
      {(noteCopy || summarize) && trigger("notes", "recordingToolsNoteActions")}
      {transcript && trigger("transcript", "recordingToolsTranscriptActions")}
    </div>
    {menu?.kind === "notes" && <Menu anchor={menu.anchor} onClose={close} label={t("recordingToolsNoteActions")}>
      {noteCopy && <>
        <MenuItem label={t("recordingToolsCopySlack")} onSelect={run(() => copy(copyRecordingNotes(meeting, labels, lang, "slack")))} />
        <MenuItem label={t("recordingToolsCopyPlain")} onSelect={run(() => copy(copyRecordingNotes(meeting, labels, lang, "plain")))} />
        <MenuItem label={t("recordingToolsCopyMarkdown")} onSelect={run(() => copy(copyRecordingNotes(meeting, labels, lang, "markdown")))} />
      </>}
      {noteCopy && summarize && <hr />}
      {summarize && <MenuItem {...summarize} onSelect={run(summarize.onSelect)} />}
    </Menu>}
    {menu?.kind === "transcript" && <Menu anchor={menu.anchor} onClose={close} label={t("recordingToolsTranscriptActions")}>
      <MenuItem label={t("recordingToolsCopyTranscript")} onSelect={run(() => copy(copyRecordingTranscript(meeting, labels)))} />
      {api.saveTranscript && <>
        <MenuItem label={t("recordingToolsExportMarkdown")} disabled={busy} onSelect={run(() => save("md"))} />
        <MenuItem label={t("recordingToolsExportText")} disabled={busy} onSelect={run(() => save("txt"))} />
      </>}
    </Menu>}
    <Notice feedback={feedback} />
  </>;
}

export function useRecordingRowTools(api: LocalMeetings, data: RecordingData, removed: (id: string) => void) {
  const [menu, setMenu] = useState<{ row: MeetingRow; anchor: Anchor }>();
  const [confirm, setConfirm] = useState<{ row: MeetingRow; anchor: Anchor }>();
  const [feedback, setFeedback] = useState<Feedback>();
  const close = useCallback(() => setMenu(undefined), []);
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
      onFeedback={setFeedback} confirm={() => { close(); setFeedback(undefined); setConfirm(menu); }} />}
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
function RowMenu({ entry: { row, anchor }, api, data, close, confirm, onFeedback }: {
  entry: RowEntry; api: LocalMeetings; data: RecordingData; close: () => void; confirm: () => void; onFeedback: (feedback: Feedback | undefined) => void;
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
  return <Menu anchor={anchor} onClose={close} label={t("recordingToolsRowActions")}>
    {canCopy && <>
      <MenuItem label={t("recordingToolsCopyNotes")} disabled={!notes && !transcript} onSelect={() => copy("notes")} />
      <MenuItem label={t("recordingToolsCopyTranscript")} disabled={!transcript} onSelect={() => copy("transcript")} />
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
