import { useEffect, useId, useRef, useState } from "react";
import { ArcaPet } from "./ArcaPet";
import { Icon } from "./Icon";
import { MarkdownContent } from "./MarkdownContent";
import type { DesktopData } from "../data/contract";
import type { LocalDetail, LocalMeeting, LocalMeetings, MeetingChat, MeetingConversation } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/meeting-actions.css";

const QUESTION_BYTES = 4 * 1024;
type MarkdownData = Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;

export function meetingActionFailureCopy(error: unknown, fallback: StringKey): StringKey {
  // The private daemon exposes fixed messages for recording actions. Never show a raw model error.
  const message = error && typeof error === "object" && "message" in error ? error.message : null;
  switch (message) {
    case "a model task is already running":
    case "a meeting is processing":
    case "a recording action is already running": return "meetingActionsBusy";
    case "the conversation changed; reopen it before trying again":
    case "the recording changed; try again with its latest notes":
    case "The recording changed. Reopen it before trying again.": return "meetingActionsChanged";
    case "The meeting model changed. Review it before trying again.": return "meetingActionsRouteChanged";
    case "The selected meeting model is not ready. Check its account in Settings and try again.": return "meetingActionsRouteUnavailable";
    case "The selected meeting model is not ready on the AI Gateway. Check Settings and try again.": return "meetingActionsGatewayRouteUnavailable";
    case "Could not generate notes through the selected AI Gateway. Usage may have been billed.": return "meetingActionsGatewayFailed";
    case "The AI Gateway returned notes Arca could not use. Usage may have been billed.": return "meetingActionsGatewayInvalidNotes";
    case "no speech recognized": return "meetingNoSpeech";
    case "Connect an AI subscription to write notes from this transcript.": return "meetingNotesNeedAi";
    case "could not read the AI Gateway setting":
    case "could not read the AI Gateway token": return "meetingActionsGatewaySetting";
    case "Transcript saved. Generate notes manually to use the selected model. Usage may be billed.": return "meetingActionsManualOnly";
    case "Meeting text exceeds the AI Gateway input limit.":
    case "saved transcript or notes exceed the model input limit": return "meetingActionsContextLimit";
    case "this meeting conversation has reached its limit": return "meetingActionsChatLimit";
    default: return fallback;
  }
}

function hasSavedTranscript(meeting: LocalMeeting) {
  return (meeting.phase === "complete" || meeting.phase === "transcriptReady" || meeting.phase === "failed")
    && meeting.segments.some((segment) => segment.text.trim());
}

export function MeetingChatButton({ api, meeting, data, className = "swiftLib-round swiftLib-glass" }: {
  api: LocalMeetings; meeting: LocalMeeting; data: MarkdownData; className?: string;
}) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  if (!api.conversation || !hasSavedTranscript(meeting)) return null;
  return <>
    <button type="button" className={`${className} meeting-actions-round`} aria-haspopup="dialog"
      aria-label={t("meetingActionsAsk")} title={t("meetingActionsAsk")} onClick={() => setOpen(true)}>
      <svg aria-hidden="true" className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.65"
        strokeLinecap="round" strokeLinejoin="round"><path d="M8 18.5a8 8 0 1 1 4 1l-5.5 2 .8-3.5Z" /></svg>
    </button>
    {open && <MeetingChatSheet api={api.conversation} id={meeting.id} data={data}
      title={meeting.notes?.title || t("meetingUntitled")} onClose={() => setOpen(false)} />}
  </>;
}

function MeetingChatSheet({ api, id, title, data, onClose }: {
  api: MeetingChat; id: string; title: string; data: MarkdownData; onClose: () => void;
}) {
  const { t } = useLanguage();
  const headingId = useId();
  const disclosureId = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const log = useRef<HTMLDivElement>(null);
  const sending = useRef(false);
  const [history, setHistory] = useState<MeetingConversation>();
  const [draft, setDraft] = useState("");
  const [pending, setPending] = useState<string>();
  const [loadError, setLoadError] = useState(false);
  const [sendError, setSendError] = useState<StringKey>();
  const [reload, setReload] = useState(0);
  const attempt = useRef<Parameters<MeetingChat["ask"]>[1] | null>(null);
  const tooLong = new TextEncoder().encode(draft.trim()).length > QUESTION_BYTES;

  useEffect(() => {
    const sheet = dialog.current;
    if (sheet && !sheet.open) sheet.showModal();
    input.current?.focus();
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    void api.read(id, controller.signal).then((result) => {
      if (!controller.signal.aborted) setHistory(result);
    }, () => { if (!controller.signal.aborted) setLoadError(true); });
    return () => controller.abort();
  }, [id, api, reload]);
  useEffect(() => { if (log.current) log.current.scrollTop = log.current.scrollHeight; }, [history, pending]);

  async function send() {
    const question = draft.trim();
    if (!question || tooLong || sending.current || !history) return;
    const after = history.turns.at(-1)?.id ?? null;
    const previous = attempt.current;
    const request = previous?.question === question && previous.after === after
      ? previous : { id: globalThis.crypto.randomUUID(), after, question };
    attempt.current = request;
    sending.current = true;
    setSendError(undefined);
    setPending(question);
    setDraft("");
    try {
      setHistory(await api.ask(id, request));
      attempt.current = null;
    } catch (error) {
      // The turn may already be saved if the connection dropped after the answer.
      if (!dialog.current?.open) return;
      const latest = await api.read(id).catch(() => undefined);
      if (latest) setHistory(latest);
      if (!latest?.turns.some((turn) => turn.id === request.id)) {
        setDraft(question);
        setSendError(meetingActionFailureCopy(error, "meetingActionsChatSendFailed"));
      }
    } finally {
      sending.current = false;
      setPending(undefined);
      input.current?.focus();
    }
  }
  return <dialog className="meeting-chat-sheet" ref={dialog} aria-labelledby={headingId} onClose={onClose}>
    <header className="meeting-chat-header">
      <ArcaPet size="nav" />
      <div className="meeting-chat-title"><h2 id={headingId}>{t("meetingActionsChatTitle")}</h2><p>{title}</p></div>
      <button type="button" className="meeting-actions-round swiftLib-round swiftLib-glass"
        aria-label={t("closeSheet")} title={t("closeSheet")} onClick={() => dialog.current?.close()}><Icon name="close" /></button>
    </header>
    <div className="meeting-chat-log" ref={log} role="log" aria-labelledby={headingId}>
      {loadError ? <div className="meeting-chat-empty">
        <p role="alert">{t("meetingActionsChatLoadFailed")}</p>
        <button type="button" className="button" onClick={() => { setLoadError(false); setReload(reload + 1); }}>{t("meetingRetry")}</button>
      </div> : !history ? <p className="meeting-chat-empty" role="status">{t("loading")}</p> :
        !history.turns.length && !pending && <div className="meeting-chat-empty">
          <h3>{t("meetingActionsChatEmpty")}</h3><p>{t("meetingActionsChatHint")}</p>
        </div>}
      {history?.turns.map((turn) => <div className="meeting-chat-turn" key={turn.id}>
        <p className="meeting-chat-question">{turn.question}</p>
        <div className="meeting-chat-answer"><MarkdownContent source={turn.answer} data={data} variant="chat" /></div>
      </div>)}
      {pending && <div className="meeting-chat-turn"><p className="meeting-chat-question">{pending}</p>
        <p className="meeting-chat-answer" role="status">{t("meetingActionsThinking")}</p></div>}
    </div>
    <form className="meeting-chat-composer" onSubmit={(event) => { event.preventDefault(); void send(); }}>
      <p id={disclosureId}>{t("meetingActionsChatPrivacy")}</p>
      {sendError && <p role="alert">{t(sendError)}</p>}
      {tooLong && <p role="alert">{t("meetingActionsChatLong")}</p>}
      <div className="meeting-chat-field swiftLib-glass">
        <textarea ref={input} rows={1} value={draft} aria-label={t("meetingActionsChatTitle")} aria-describedby={disclosureId}
          placeholder={t("meetingActionsChatTitle")} readOnly={pending !== undefined} onChange={(event) => setDraft(event.currentTarget.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); void send(); }
          }} />
        <button type="submit" aria-label={t("meetingActionsChatSend")} disabled={!history || !draft.trim() || !!pending || tooLong}>
          <Icon name="arrow" />
        </button>
      </div>
    </form>
  </dialog>;
}

type SummaryState = { kind: "busy" | "unchanged" | "saved"; revision: string } | { kind: "error"; copy: StringKey };

export function useMeetingResummarize({ api, detail }: { api: LocalMeetings; detail?: LocalDetail }) {
  const { t } = useLanguage();
  const inFlight = useRef(false);
  const [state, setState] = useState<SummaryState>();
  const busy = state?.kind === "busy";
  const revision = detail?.actionRevision;
  const waitingForRefresh = state?.kind === "saved" && state.revision === revision;
  const noteModel = detail?.noteModel;
  const available = !!detail && !!revision && noteModel !== undefined && detail.canResummarize && hasSavedTranscript(detail.meeting);
  const item = api.resummarize && detail ? {
    label: t(busy ? "meetingActionsSummarizing" : detail.meeting.notes ? "meetingActionsSummarize" : "meetingActionsGenerate"),
    title: t(!available ? "meetingActionsSummarizeUnavailable" : noteModel?.allowMetered ? "meetingActionsMeteredNotice"
      : detail.meeting.notes ? "meetingActionsSummarizeHelp" : "meetingActionsSummarizeFirstHelp"),
    disabled: !available || busy || waitingForRefresh,
    onSelect: () => {
      if (!available || !api.resummarize || !revision || inFlight.current || waitingForRefresh) return;
      inFlight.current = true;
      setState({ kind: "busy", revision });
      void api.resummarize(detail.meeting.id, { expectedRevision: revision, expectedNoteModel: noteModel }).then((changed) => {
        setState({ kind: changed ? "saved" : "unchanged", revision });
      }, (error: unknown) => setState({ kind: "error", copy: meetingActionFailureCopy(error, "meetingActionsSummarizeError") })).finally(() => { inFlight.current = false; });
    },
  } : undefined;
  const status = state?.kind === "error" ? <p className="meeting-actions-status" role="alert">{t(state.copy)}</p>
    : state ? <p className="meeting-actions-status" role="status">{t(
      state.kind === "busy" ? "meetingActionsSummarizing" : state.kind === "saved" ? "meetingActionsSummarized" : "meetingActionsNoChange",
    )}</p> : null;
  return { item, status, busy };
}
