import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import type { PrintedPdf } from "../data/contract";
import type { LocalMeeting, MeetingSharing, ShareApproval, ShareAttachment, ShareDelivery, ShareSettings, ShareState, SlackTargets } from "../data/localMeetings";
import { formatBytes, pdfName } from "../data/meetingPdf";
import type { Language, StringKey, Translate } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Icon } from "../components/Icon";
import { Select, SelectItem } from "../components/Select";
import "../styles/meeting-share.css";

/** The outgoing text. The daemon builds it (`summary` in share/offer.rs, sent as `text` in the share
 *  state), so the card and the one-click popup send the same words; this is only the fallback for
 *  when the daemon sent none (the notes are too long for one Slack message). It is the whole notes,
 *  uncut, for the person to shorten: promises, decisions, then every topic. */
export function shareSummary(notes: NonNullable<LocalMeeting["notes"]>, t: Translate) {
  const parts = [notes.tldr.trim()];
  if (notes.promises.length) {
    parts.push(`## ${t("meetingPromises")}\n` + notes.promises
      .map((p) => `- ${[p.who, p.what, p.due].filter(Boolean).join(" · ")}`).join("\n"));
  }
  if (notes.decisions.length) parts.push(`## ${t("decisions")}\n` + notes.decisions.map((d) => `- ${d}`).join("\n"));
  for (const topic of notes.topics) {
    const title = topic.title.trim(), body = topic.body.trim();
    if (title || body) parts.push(title && body ? `## ${title}\n${body}` : title ? `## ${title}` : body);
  }
  return parts.filter(Boolean).join("\n\n");
}

// This card's newer words. en.json and ko.json are being edited by several slices at once, so these
// live here; `satisfies` keeps both languages complete. Fold in when quiet.
const en = {
  noPdf: "No PDF attached",
  legacyPdf: "A PDF was selected. File details are unavailable.",
  approvedPdf: "PDF selected for this attempt · {name}",
  omittedPdf: "The PDF includes {count} topics omitted from the message.",
  omittedOne: "The PDF includes 1 topic omitted from the message.",
  changedAccount: "The connected account changed. Check your Gmail and Slack connections before sending.",
  changedNotes: "The notes changed. Check the updated message before sending.",
  legacyApproval: "Approve the current accounts for this message",
  legacyRecord: "This earlier record doesn’t identify the sending account.",
  identifyAccount: "Couldn’t verify the sending account. Reload to check it before approving.",
  reloadAccounts: "Reload accounts",
  connectedMail: "Connected Gmail account",
  connectedSlack: "Connected Slack account",
  disconnected: "Not connected",
  recordedPdf: "PDF on record · {name}",
  otherVersion: "The previous PDF is from a different version of these notes. Review the new PDF before attaching it.",
  retryPdf: "To include the PDF, preview it and select it again.",
  missingSlack: "The Slack destination couldn't be verified. Check your Slack connection.",
  attachOriginal: "Attach the PDF of the original notes",
  attachEdited: "The text was edited, so the PDF of the original notes is not attached.",
  needsCheck: "Needs checking",
  resend: "Send again (may duplicate)",
  resendWarning: "These may already have arrived. Sending again can make a duplicate.",
  resendConfirm: "Send again anyway",
  cancel: "Cancel",
  suggested: "Invited to {title} on your calendar",
  addSuggested: "Add {email}",
  elsewhere: "Already sent from another device.",
  elsewherePartial: "Some recipients were reached from another device.",
  elsewhereClaimed: "Sharing was started on another device.",
  elsewhereUncertain: "Check sharing on the device that recorded this meeting.",
  elsewhereFailed: "The share was not delivered. Review it on the recording device.",
  upgrade: "Update Arca on your iPhone and reconnect before sharing this meeting.",
  recordingDevice: "Approve and send on the device that recorded this meeting.",
  pdfBadge: "PDF",
  pdfMaking: "Making the PDF…",
  pdfFailed: "Couldn't make the PDF. The notes still go out as text.",
  pdfPages: "PDF · {pages} pages · {size}",
  pdfPage: "PDF · 1 page · {size}",
  pdfOpen: "Open {name}",
  pdfPreview: "Preview",
  pdfAttached: "Attached to each email. Slack gets the text.",
  pdfAttachedEmail: "Attached to each email.",
  pdfSentWith: "Sent with {name}",
  close: "Close",
  connect: "Connect",
  connectGmail: "Connect Gmail",
  connectSlack: "Connect Slack",
  connectWaiting: "Finish connecting in your browser, then come back here.",
  connectFailed: "Couldn't start connecting. Check your connection and try again.",
  retry: "Retry",
  signInToConnect: "Sign in to Arca to connect Gmail or Slack here.",
};
const ko: typeof en = {
  needsCheck: "확인 필요",
  resend: "다시 보내기 (중복될 수 있어요)",
  resendWarning: "이미 도착했을 수도 있어요. 다시 보내면 같은 내용이 두 번 갈 수 있어요.",
  resendConfirm: "그래도 다시 보내기",
  cancel: "취소",
  suggested: "캘린더 일정 {title} 참석자",
  addSuggested: "{email} 추가",
  elsewhere: "다른 기기에서 이미 보냈어요.",
  elsewherePartial: "다른 기기에서 일부 받는 사람에게 보냈어요.",
  elsewhereClaimed: "다른 기기에서 공유를 시작했어요.",
  elsewhereUncertain: "이 회의를 녹음한 기기에서 공유 상태를 확인해 주세요.",
  elsewhereFailed: "전송하지 못했어요. 녹음한 기기에서 확인해 주세요.",
  upgrade: "iPhone에서 Arca를 업데이트한 후 다시 연결해야 이 회의록을 공유할 수 있어요.",
  recordingDevice: "이 회의를 녹음한 기기에서 승인하고 보내 주세요.",
  pdfBadge: "PDF",
  pdfMaking: "PDF를 만들고 있어요…",
  pdfFailed: "PDF를 만들지 못했어요. 회의록은 글로 보내져요.",
  pdfPages: "PDF · {pages}쪽 · {size}",
  pdfPage: "PDF · 1쪽 · {size}",
  pdfOpen: "{name} 열기",
  pdfPreview: "미리보기",
  pdfAttached: "이메일마다 첨부돼요. Slack에는 글만 가요.",
  pdfAttachedEmail: "이메일마다 첨부돼요.",
  pdfSentWith: "{name} 첨부해서 보냈어요",
  close: "닫기",
  noPdf: "PDF 첨부 안 함",
  legacyPdf: "PDF를 선택했지만 파일 정보가 남아 있지 않아요.",
  approvedPdf: "이번에 첨부하기로 한 PDF · {name}",
  omittedPdf: "본문에서 빠진 주제 {count}개가 PDF에 들어 있어요.",
  omittedOne: "본문에서 빠진 주제 1개가 PDF에 들어 있어요.",
  changedAccount: "연결 계정이 바뀌었어요. Gmail과 Slack 계정을 확인해 주세요.",
  changedNotes: "회의록이 바뀌었어요. 다시 확인해 주세요.",
  legacyApproval: "이 계정으로 보낼게요",
  legacyRecord: "이전 기록에는 보낸 계정 정보가 없어요.",
  identifyAccount: "보낼 계정을 확인하지 못했어요. 계정을 다시 불러온 뒤 확인해 주세요.",
  reloadAccounts: "계정 다시 불러오기",
  connectedMail: "연결된 Gmail 계정",
  connectedSlack: "연결된 Slack 계정",
  disconnected: "연결 안 됨",
  recordedPdf: "이전 기록에 남은 PDF · {name}",
  otherVersion: "지난번 PDF와 지금 회의록의 버전이 달라요. 새 PDF를 확인한 뒤 첨부해 주세요.",
  retryPdf: "PDF도 보내려면 미리 보고 다시 선택해 주세요.",
  missingSlack: "받을 곳을 확인할 수 없어요. Slack 연결을 확인해 주세요.",
  attachOriginal: "원본 회의록 PDF 첨부",
  attachEdited: "글을 고쳐서 원본 회의록 PDF는 첨부하지 않아요.",
  connect: "연결하기",
  connectGmail: "Gmail 연결하기",
  connectSlack: "Slack 연결하기",
  connectWaiting: "브라우저에서 연결을 마친 뒤 여기로 돌아오세요.",
  connectFailed: "연결을 시작하지 못했어요. 인터넷을 확인하고 다시 시도해 주세요.",
  retry: "다시 시도",
  signInToConnect: "Arca에 로그인하면 여기서 Gmail이나 Slack을 연결할 수 있어요.",
};
const copy = { en, ko } satisfies Record<Language, typeof en>;

/** The daemon's extra fields: a suggested event's attendees and a send claimed by another device. */
type CardState = ShareState & {
  /** The outgoing text, built by the daemon. Null when it does not fit one message. */
  text?: string | null;
  /** A click covering every email can establish the choice even on an older daemon. */
  approval?: { meeting: string; pdfName: string | null };
  suggestion?: { title: string; emails: string[] } | null;
  elsewhere?: {
    status?: "upgrade" | "remote" | "claimed" | "uncertain" | "partial" | "failed" | "complete";
    sharedAt?: number | string | null;
    sharedTo?: string | null;
    sharedSlackChannel?: string | null;
  } | null;
  /** False for the signed-out Mac user: only a signed-in account can start a connection here. */
  canConnect?: boolean;
};
type Approval = ShareApproval & { resendUnknown?: true };
type Words = typeof en;
/** The meeting as a PDF, made on this Mac when the card opens. */
export type MeetingPdf = { notesVersion?: string; make(): Promise<PrintedPdf> };
type PdfState = { status: "making" } | { status: "ready"; source: MeetingPdf; pdf: PrintedPdf; url: string } | { status: "failed" };

function pdfBlobUrl(base64: string) {
  const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
  return URL.createObjectURL(new Blob([bytes], { type: "application/pdf" }));
}

/** Makes the PDF once per meeting view and keeps a blob URL for the preview. */
function useMeetingPdf(source: MeetingPdf | undefined) {
  const [state, setState] = useState<PdfState | null>(source ? { status: "making" } : null);
  useEffect(() => {
    if (!source) return;
    let active = true;
    let url: string | null = null;
    setState({ status: "making" });
    source.make().then((pdf) => {
      if (!active) return;
      url = pdfBlobUrl(pdf.base64);
      setState({ status: "ready", source, pdf, url });
    }, () => { if (active) setState({ status: "failed" }); });
    return () => { active = false; if (url) URL.revokeObjectURL(url); };
  }, [source]);
  if (!source) return null;
  return state?.status === "ready" && state.source !== source ? { status: "making" as const } : state;
}

/** The attachment chip: file icon, name, pages and size. Clicking opens the preview. */
function PdfChip({ name, state, words, lang, onOpen }: { name: string; state: PdfState; words: Words; lang: Language; onOpen: () => void }) {
  const ready = state.status === "ready" ? state : null;
  const meta = ready ? (ready.pdf.pages === 1 ? words.pdfPage : words.pdfPages.replace("{pages}", String(ready.pdf.pages)))
    .replace("{size}", formatBytes(ready.pdf.bytes, lang)) : state.status === "making" ? words.pdfMaking : words.pdfFailed;
  if (state.status === "failed") return <p className="meeting-share-hint" role="status">{meta}</p>;
  return (
    <button type="button" className="meeting-pdf-chip" disabled={!ready} onClick={onOpen}
      aria-label={words.pdfOpen.replace("{name}", name)} aria-busy={state.status === "making" || undefined}>
      <svg aria-hidden="true" className="meeting-pdf-icon" viewBox="0 0 28 34">
        <path d="M3 1h15l7 7v23a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V3a2 2 0 0 1 2-2z" />
        <path d="M18 1v5a2 2 0 0 0 2 2h5" className="meeting-pdf-fold" />
        <text x="14" y="25" textAnchor="middle">{words.pdfBadge}</text>
      </svg>
      <span className="meeting-pdf-text"><strong>{name}</strong><small>{meta}</small></span>
    </button>
  );
}

function PdfPreview({ name, url, words, action, onClose }: { name: string; url: string; words: Words; action?: ReactNode; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { dialog.current?.showModal(); }, []);
  return (
    <dialog ref={dialog} className="meeting-pdf-preview" aria-label={name} onClose={onClose}
      onClick={(event) => { if (event.target === event.currentTarget) dialog.current?.close(); }}>
      <header>
        <strong>{name}</strong>
        <button type="button" className="icon-button subtle" aria-label={words.close} onClick={() => dialog.current?.close()}><Icon name="close" /></button>
      </header>
      <iframe title={words.pdfPreview} src={url} />
      {action && <footer>{action}</footer>}
    </dialog>
  );
}

const pending = (d: ShareDelivery) => d.startedAt !== null && d.sentAt === null && d.error === null;
/** It may have gone out (cut off, timed out): never sent again without an explicit confirm. */
const unknown = (d: ShareDelivery) => d.error === "unknown" || d.error === "interrupted";
const emailPattern = /^[^\s@<>,;:"()[\]\\]+@[^\s@<>,;:"()[\]\\]+\.[^\s@<>,;:"()[\]\\]+$/;

function SlackPicker({ targets, value, onChange, label, none, className = "meeting-share-field" }: {
  targets: SlackTargets; value: string | null; onChange: (value: string | null) => void; label: StringKey; none: StringKey; className?: string;
}) {
  const { t } = useLanguage();
  return (
    <Select className={className} label={t(label)} selectedKey={value ?? ""} onSelectionChange={(key) => onChange(String(key) || null)}>
      <SelectItem id="">{t(none)}</SelectItem>
      {targets.me ? <SelectItem id={targets.me}>{t("meetingShareSlackMe")}</SelectItem> : null}
      {targets.channels.map((c) => <SelectItem key={c.id} id={c.id} textValue={c.name}>{"#" + c.name}</SelectItem>)}
      {value && value !== targets.me && !targets.channels.some((c) => c.id === value) ? <SelectItem id={value}>{value}</SelectItem> : null}
    </Select>
  );
}

// Old daemons omit per-address PDF metadata. Carry our own choice only across status
// updates for that same approval, never onto another meeting or a different receipt.
function refreshReceipt(previous: CardState | undefined, next: CardState, meeting: string): CardState {
  const before = previous?.shared, after = next.shared;
  if (previous?.approval?.meeting !== meeting || !before || !after || before.approvedAt == null
    || before.approvedAt !== after.approvedAt || before.subject !== after.subject || before.summary !== after.summary
    || before.slack?.to !== after.slack?.to || before.withAttachment !== after.withAttachment
    || before.attachment?.name !== after.attachment?.name || before.accounts?.[0] !== after.accounts?.[0]
    || before.accounts?.[1] !== after.accounts?.[1] || before.emails.length !== after.emails.length
    || before.emails.some((d, i) => d.to !== after.emails[i]?.to)) return next;
  return { ...next, approval: previous.approval };
}

export function MeetingShareCard({ api, meeting, pdf, notesVersion = pdf?.notesVersion, editRevision = 0, openLink }: { api: MeetingSharing; meeting: LocalMeeting; pdf?: MeetingPdf; notesVersion?: string; editRevision?: number; openLink?: (url: string) => Promise<void> }) {
  const { t, lang } = useLanguage();
  const words = copy[lang];
  const notes = meeting.notes;
  const pdfState = useMeetingPdf(pdf);
  const [previewing, setPreviewing] = useState(false);
  const fileName = pdfName(notes?.title || t("meetingUntitled"));
  const [state, setState] = useState<CardState>();
  const lastVersion = useRef<{ version?: string; revision: number }>({ revision: editRevision });
  // The detail revision advances after a save in this window, not on background reads.
  const [shownRevision, setShownRevision] = useState(editRevision);
  const [updatedNotes, setUpdatedNotes] = useState(false);
  const [approvedLegacy, setApprovedLegacy] = useState<CardState>();
  const [loadFailed, setLoadFailed] = useState(false);
  const [summaryDraft, setSummary] = useState<string>();
  /** The PDF is the original notes. Once the text is edited it is no longer attached, unless the person ticks it again. */
  const [attachChoice, setAttachChoice] = useState<{ checked: boolean; source?: MeetingPdf; text: string; record?: number | null }>();
  // The daemon's text when it sent one, so the card and the popup agree; else the whole notes.
  const summary = summaryDraft ?? (state?.text ?? (notes ? shareSummary(notes, t) : ""));
  const [recipients, setRecipients] = useState<string[]>([]);
  const [draft, setDraft] = useState("");
  const [selectedSlack, setSlack] = useState<string | null>(null);
  const [targets, setTargets] = useState<SlackTargets>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [confirming, setConfirming] = useState(false);
  /** The app being connected in the browser (the card waits for that one), and the one that could not be started. */
  const [connecting, setConnecting] = useState<"GMAIL" | "SLACK" | null>(null);
  const [connectFailed, setConnectFailed] = useState<"GMAIL" | "SLACK" | null>(null);
  /** Bumped when the window regains focus after connecting, so the card reads its state again. */
  const [reload, setReload] = useState(0);
  /** Recipients and the Slack default already offered once: a re-read only adds what is new, so a removed recipient stays removed. */
  const firstAccounts = useRef<ShareState["accounts"]>(undefined);
  const [mailboxChanged, setMailboxChanged] = useState(false);
  const offered = useRef(new Set<string>());
  const slackOffered = useRef(false);
  /** Replies apply in the order their reads started: a reply older than one already shown is dropped,
   *  but a slow reply is never dropped just because a newer read is still on its way. */
  const readsStarted = useRef(0);
  const shownRead = useRef(0);
  const read = useCallback(async () => {
    const ticket = ++readsStarted.current;
    try {
      const next: CardState = await api.state(meeting.id);
      if (ticket < shownRead.current) return undefined;
      shownRead.current = ticket;
      if (next.notesVersion && lastVersion.current.version && next.notesVersion !== lastVersion.current.version) {
        setUpdatedNotes(lastVersion.current.revision === editRevision || next.notesVersion !== notesVersion);
      }
      setShownRevision(editRevision);
      lastVersion.current = { version: next.notesVersion, revision: editRevision };
      setState((previous) => refreshReceipt(previous, next, meeting.id));
      setLoadFailed(false);
      if (!next.shared && next.accounts) {
        const previous = firstAccounts.current;
        if (previous?.some((id, i) => id && id !== next.accounts?.[i])) {
          setMailboxChanged(true);
          setSlack(null);
          return next;
        }
        firstAccounts.current = next.accounts;
      }
      // The shown read (not whichever effect started it) offers its new recipients and Slack default, in the same render.
      const added = next.recipients.filter((r) => !offered.current.has(r.toLowerCase()));
      for (const r of next.recipients) offered.current.add(r.toLowerCase());
      if (added.length) setRecipients((list) => [...list, ...added.filter((r) => !list.some((x) => x.toLowerCase() === r.toLowerCase()))]);
      if (next.slack && !slackOffered.current) { slackOffered.current = true; setSlack((current) => current ?? next.slackChannel); }
      return next;
    } catch { if (ticket >= shownRead.current) setLoadFailed(true); return undefined; }
  }, [api, meeting.id, editRevision, notesVersion]);
  const savedHere = editRevision !== shownRevision;
  useEffect(() => { void read(); }, [read, reload]);
  const slackLinked = state?.slack ?? false;
  useEffect(() => {
    setTargets(undefined);
    if (!slackLinked) return;
    let active = true;
    api.slack().then((value) => {
      if (active && value.connected) setTargets({ ...value, channels: value.channels.filter((c) => c.name.trim()) });
    }, () => { if (active) setTargets(undefined); });
    return () => { active = false; };
  }, [api, slackLinked, state?.accounts?.[1]]);
  const verified = targets?.account?.trim() && targets.account === state?.accounts?.[1] ? targets : undefined;
  const knownSlack = (id: string | null) => !!id && (verified?.me === id || !!verified?.channels.some((c) => c.id === id));
  const slack = knownSlack(selectedSlack) ? selectedSlack : null;
  // After the browser step, read the card again on focus and every 3 s for up to 2 minutes,
  // since the link may turn ACTIVE a moment after the person comes back.
  useEffect(() => {
    if (!connecting) return;
    const again = () => setReload((n) => n + 1);
    window.addEventListener("focus", again);
    let tries = 0;
    const timer = setInterval(() => { if (++tries > 40) clearInterval(timer); else again(); }, 3000);
    return () => { window.removeEventListener("focus", again); clearInterval(timer); };
  }, [connecting]);
  useEffect(() => { if (state && connecting && state[connecting === "GMAIL" ? "gmail" : "slack"]) setConnecting(null); }, [state, connecting]);
  const shared = state?.shared ?? null;
  const deliveries = shared ? [...shared.emails, ...(shared.slack ? [shared.slack] : [])] : [];
  const sending = deliveries.some(pending);
  useEffect(() => {
    if (!sending || busy) return;
    const timer = setTimeout(() => void read(), 1500);
    return () => clearTimeout(timer);
  }, [sending, busy, read, state]);
  const sentAttachment = shared?.attachment ?? null;
  const edited = summaryDraft !== undefined && summaryDraft !== (state?.text ?? (notes ? shareSummary(notes, t) : ""));
  const leftOut = Math.max(shared?.leftOut ?? 0, state?.leftOut ?? 0);
  const changedNotes = !!notesVersion && notesVersion !== state?.notesVersion;
  const attachPdf = attachChoice && attachChoice.source === pdf && attachChoice.text === summary && attachChoice.record === shared?.approvedAt
    ? attachChoice.checked : !shared && !edited && !leftOut && !changedNotes && !attachChoice;
  const legacy = !!(shared && !shared.accounts && state?.accounts);
  const accounts = shared?.accounts ?? state?.accounts;
  const accountChanged = shared?.accounts && state?.accounts
    ? shared.accounts.some((id, index) => id !== state.accounts?.[index]) : mailboxChanged;
  const needsEmail = !!shared?.emails.some((d) => d.sentAt === null);
  const needsSlack = shared?.slack?.sentAt === null;
  const unidentified = (needsEmail && (!accounts?.[0] || !state?.gmailAddress?.trim()))
    || (needsSlack && (!accounts?.[1] || !state?.slackTeam?.trim()));
  const needsApproval = legacy && (unidentified || approvedLegacy !== state);
  const pdfChoice = pdfState && state?.gmail && pdfState.status !== "failed" && (
    <>
      <label className="meeting-share-attach">
        <input type="checkbox" checked={attachPdf}
          onChange={(e) => setAttachChoice({ checked: e.currentTarget.checked, source: pdf, text: summary, record: shared?.approvedAt })} />
        {words.attachOriginal}
      </label>
      {leftOut > 0 && <p className="meeting-share-hint">{leftOut === 1 ? words.omittedOne : words.omittedPdf.replace("{count}", String(leftOut))}</p>}
    </>
  );
  /** The attachment chip and its preview; `action` is the send button repeated in the preview. */
  const pdfBlock = (hint: string | null, action?: ReactNode) => pdfState && (
    <div className="meeting-pdf">
      <PdfChip name={fileName} state={pdfState} words={words} lang={lang} onOpen={() => setPreviewing(true)} />
      {hint && pdfState.status === "ready" && <p className="meeting-share-hint">{hint}</p>}
      {previewing && pdfState.status === "ready" && (
        <PdfPreview name={fileName} url={pdfState.url} words={words} action={action} onClose={() => setPreviewing(false)} />
      )}
    </div>
  );
  /** Connects one app for this account: the server (through the daemon) starts it, the browser finishes it. */
  async function connect(toolkit: "GMAIL" | "SLACK") {
    setConnecting(null); setConnectFailed(null);
    // No fallback to Settings: the Mac's own local links must never stand in for this account's.
    try {
      if (!api.connect || !openLink) throw new Error("connecting is not available");
      await openLink((await api.connect(toolkit)).url);
      setConnecting(toolkit);
    } catch { setConnectFailed(toolkit); }
  }
  const connectError = connectFailed && (
    <p role="alert" className="meeting-share-hint">{words.connectFailed} <button type="button" className="text-button" onClick={() => void connect(connectFailed)}>{words.retry}</button></p>
  );
  const connectButtons = (primary: boolean) => (<>
    <button type="button" className={primary ? "button primary" : "button"} onClick={() => void connect("GMAIL")}>{words.connectGmail}</button>
    <button type="button" className="button" onClick={() => void connect("SLACK")}>{words.connectSlack}</button>
  </>);
  if (!notes) return null;
  if (!state) return loadFailed ? <section className="swiftLib-card meeting-share"><p role="alert">{t("meetingLoadError")}</p></section> : null;
  if (state.elsewhere) {
    const { status, sharedTo, sharedSlackChannel } = state.elsewhere;
    const label = status === "upgrade" ? words.upgrade
      : status === "remote" ? words.recordingDevice
      : status === "uncertain" ? words.elsewhereUncertain
      : status === "failed" ? words.elsewhereFailed
      : status === "partial" ? words.elsewherePartial
      : status === "claimed" ? words.elsewhereClaimed
      : status === "complete" || sharedTo || sharedSlackChannel ? words.elsewhere : words.elsewhereUncertain;
    const destinations = [sharedTo, sharedSlackChannel].filter(Boolean).join(", ");
    return (
      <section className="swiftLib-card meeting-share" aria-labelledby="meeting-share-title">
        <h3 id="meeting-share-title" className="swiftLib-cardHeading">{t("meetingShareTitle")}</h3>
        <p role="status" className="meeting-share-done">{label}</p>
        {destinations && <p className="meeting-share-hint">{destinations}</p>}
      </section>
    );
  }
  if (!state.gmail && !state.slack && !shared) {
    return (
      <section className="swiftLib-card meeting-share" aria-labelledby="meeting-share-title">
        <h3 id="meeting-share-title" className="swiftLib-cardHeading">{t("meetingShareTitle")}</h3>
        {state.canConnect === false ? (
          <p className="meeting-share-hint">{words.signInToConnect}</p>
        ) : (<>
          <p className="meeting-share-hint">{t("meetingShareConnect")}</p>
          <div className="meeting-share-actions">{connectButtons(true)}</div>
        </>)}
        {connecting && <p role="status" className="meeting-share-hint">{words.connectWaiting}</p>}
        {connectError}
        {pdfBlock(null)}
      </section>
    );
  }

  function add(raw: string) {
    const parts = raw.split(/[\s,;]+/).map((p) => p.trim()).filter(Boolean);
    const valid = parts.filter((p) => emailPattern.test(p));
    setRecipients((list) => [...list, ...valid.filter((p) => !list.some((r) => r.toLowerCase() === p.toLowerCase()))]);
    setDraft(parts.filter((p) => !emailPattern.test(p)).join(" "));
  }
  async function approve(list: string[], channel: string | null, send: boolean, resendUnknown = false) {
    if (!notes || accountChanged || needsApproval || (channel && !knownSlack(channel)) || (changedNotes && (!shared || attachPdf))) return;
    setBusy(true); setFailed(false); setConfirming(false); setUpdatedNotes(false);
    const attachment: ShareAttachment | null = list.length > 0 && attachPdf && pdfState?.status === "ready"
      ? { name: fileName, data: pdfState.pdf.base64, ...(pdf?.notesVersion ? { notesVersion: pdf.notesVersion } : {}) } : null;
    const body: Approval = {
      subject: shared?.subject || notes.title || t("meetingUntitled"),
      summary: shared?.summary || summary, recipients: list, slackChannel: channel, send,
      ...(accounts ? { accounts } : {}),
      ...(state?.notesVersion ? { notesVersion: state.notesVersion } : {}),
      ...(legacy ? { reapproveLegacy: true as const } : {}),
      ...(resendUnknown ? { resendUnknown: true as const } : {}),
      ...(attachment ? { attachment } : {}),
    };
    setPreviewing(false);
    setApprovedLegacy(undefined);
    setAttachChoice({ checked: false, text: summary });
    try {
      const next = await api.approve(meeting.id, body);
      // Reads started before the approval must not replace the receipt.
      shownRead.current = ++readsStarted.current;
      const approval = next.emails.length && next.emails.every((d) => list.includes(d.to))
        ? { meeting: meeting.id, pdfName: attachment?.name ?? null } : undefined;
      setState((previous) => previous && { ...previous, shared: next, approval });
    } catch {
      setFailed(true);
      // The daemon may have sent some before failing: show what it recorded.
      await read();
    } finally { setBusy(false); }
  }
  function resend(list: ShareDelivery[], resendUnknown: boolean) {
    if (!shared) return;
    const channel = shared.slack && list.includes(shared.slack) ? shared.slack.to : null;
    void approve(list.filter((d) => d !== shared.slack).map((d) => d.to), channel, true, resendUnknown);
  }

  const sent = deliveries.filter((d) => d.sentAt !== null);
  const unconfirmed = deliveries.filter(unknown);
  const broken = deliveries.filter((d) => d.error !== null && !unknown(d));
  const unsent = deliveries.filter((d) => d.sentAt === null && d.startedAt === null && d.error === null);
  const time = (ms: number) => new Intl.DateTimeFormat(lang, { hour: "numeric", minute: "2-digit" }).format(new Date(ms));
  const label = (d: ShareDelivery) => d === shared?.slack
    ? (d.to === verified?.me ? t("meetingShareSlackMe") : "#" + (verified?.channels.find((c) => c.id === d.to)?.name ?? d.to))
    : d.to;


  if (shared) {
    // Older records tracked only the whole attempt. Never infer individual choices from them.
    const legacyPdf = (shared.withAttachment || sentAttachment) && !sentAttachment?.notesVersion;
    const individualPdf = !legacy && !legacyPdf && shared.emails.some((d) => d.attachment !== undefined);
    const missingSlack = !!shared.slack && !shared.slack.sentAt && !knownSlack(shared.slack.to);
    const disabled = (list: ShareDelivery[]) => busy || accountChanged || needsApproval
      || (!!accounts && list.some((d) => d === shared.slack ? !accounts[1] : !accounts[0]))
      || (missingSlack && !!shared.slack && list.includes(shared.slack))
      || (attachPdf && (changedNotes || pdfState?.status !== "ready"));
    const last = Math.max(0, ...sent.map((d) => d.sentAt ?? 0));
    return (
      <section className="swiftLib-card meeting-share" aria-labelledby="meeting-share-title">
        <h3 id="meeting-share-title" className="swiftLib-cardHeading">{t("meetingShareTitle")}</h3>
        {sent.length > 0 && (
          <p role="status" className="meeting-share-done">
            {t("meetingShareSent").replace("{count}", String(sent.length)).replace("{time}", time(last))}
          </p>
        )}
        {accountChanged && <p role="alert">{words.changedAccount}</p>}
        {missingSlack && <p role="alert">{words.missingSlack}</p>}
        {legacy && !sending && (needsEmail || needsSlack) && (
          <div className="meeting-share-message">
            <p>{words.legacyRecord}</p>
            {needsEmail && <p>{[t("gmailMemory.title"), accounts?.[0] ? state.gmailAddress?.trim() || words.connectedMail : words.disconnected].join(" · ")}</p>}
            {needsSlack && <p>{[t("meetingShareSlack"), accounts?.[1] ? state.slackTeam?.trim() || words.connectedSlack : words.disconnected].join(" · ")}</p>}
            {unidentified && <p role="alert">{words.identifyAccount}{" "}
              <button type="button" className="text-button" onClick={() => void read()}>{words.reloadAccounts}</button>
            </p>}
            <label className="meeting-share-attach">
              <input type="checkbox" disabled={unidentified} checked={!needsApproval}
                onChange={(e) => setApprovedLegacy(e.currentTarget.checked ? state : undefined)} />
              {words.legacyApproval}
            </label>
          </div>
        )}
        {shared.legacyAttachment && <p className="meeting-share-hint">{words.recordedPdf.replace("{name}", shared.legacyAttachment.name)}</p>}
        {!individualPdf && shared.emails.length > 0 && (
          sentAttachment ? <p className="meeting-share-hint">{(legacyPdf && state.approval?.pdfName !== sentAttachment.name ? words.recordedPdf
            : sent.some((d) => d !== shared.slack) ? words.pdfSentWith : words.approvedPdf).replace("{name}", sentAttachment.name)}</p>
          : legacyPdf ? <p className="meeting-share-hint">{words.legacyPdf}</p>
          : state.approval?.pdfName === null && <p className="meeting-share-hint">{words.noPdf}</p>
        )}
        {!sending && (broken.length > 0 || unsent.length > 0 || unconfirmed.length > 0) && (
          <details className="meeting-share-message" open>
            <summary>{shared.subject}</summary>
            <p>{shared.summary}</p>
          </details>
        )}
        {!sending && needsEmail && pdfState && <>
          {sentAttachment?.notesVersion && pdf?.notesVersion && sentAttachment.notesVersion !== pdf.notesVersion &&
            <p className="meeting-share-hint">{words.otherVersion}</p>}
          {pdfBlock(shared.withAttachment ? words.retryPdf : null)}
          {pdfChoice}
          {changedNotes && attachPdf && <p role="alert">{words.changedNotes}</p>}
        </>}
        {sending && <p role="status">{t("meetingShareSending")}</p>}
        {!sending && unsent.length > 0 && sent.length === 0 && broken.length === 0 && <p>{t("meetingShareApproved")}</p>}
        <ul className="meeting-share-list">
          {deliveries.map((d) => (
            <li key={(d === shared.slack ? "slack:" : "") + d.to}
              data-state={d.sentAt ? "sent" : unknown(d) ? "unknown" : d.error ? "failed" : "waiting"}>
              <span>{label(d)}{individualPdf && d !== shared.slack && d.attachment !== undefined &&
                <small className="meeting-delivery-pdf">{d.attachment ? d.attachment.name : words.noPdf}</small>}</span>
              <small>{d.sentAt ? time(d.sentAt) : unknown(d) ? words.needsCheck
                : d.error ? t("meetingShareFailed").replace("{reason}", d.error) : pending(d) ? t("meetingShareSending") : ""}</small>
            </li>
          ))}
        </ul>
        {!sending && (broken.length > 0 || unsent.length > 0) && (
          <button type="button" className="button" disabled={disabled([...broken, ...unsent])} onClick={() => resend([...broken, ...unsent], false)}>
            {t(broken.length ? "meetingShareRetry" : "meetingShareSendNow")}
          </button>
        )}
        {!sending && unconfirmed.length > 0 && (
          <div className="meeting-share-unknown">
            <p>{t("meetingShareUnconfirmed")}</p>
            {confirming ? (
              <div role="group" aria-label={words.resend}>
                <p role="alert">{words.resendWarning}</p>
                <button type="button" className="button" disabled={disabled(unconfirmed)} onClick={() => resend(unconfirmed, true)}>{words.resendConfirm}</button>
                <button type="button" className="button" onClick={() => setConfirming(false)}>{words.cancel}</button>
              </div>
            ) : (
              <button type="button" className="button" disabled={disabled(unconfirmed)} onClick={() => setConfirming(true)}>{words.resend}</button>
            )}
          </div>
        )}
        {failed && <p role="alert">{t("meetingShareError")}</p>}
      </section>
    );
  }

  const ready = (state.gmail && recipients.length > 0) || (state.slack && slack !== null);
  const sendButton = (
    <button type="button" className="button primary" disabled={busy || accountChanged || changedNotes || !ready || !summary.trim() || pdfState?.status === "making"}
      onClick={() => void approve(state.gmail ? recipients : [], state.slack ? slack : null, state.autoSend)}>
      {t(busy ? "meetingShareSending" : state.autoSend ? "meetingShareApprove" : "meetingShareApproveOnly")}
    </button>
  );
  const suggestion = state.suggestion;
  const suggested = suggestion?.emails.filter((e) => !recipients.some((r) => r.toLowerCase() === e.toLowerCase())) ?? [];
  return (
    <section className="swiftLib-card meeting-share" aria-labelledby="meeting-share-title">
      <h3 id="meeting-share-title" className="swiftLib-cardHeading">{t("meetingShareTitle")}</h3>
      <label className="meeting-share-field">{t("meetingShareSummary")}
        <textarea rows={8} value={summary} onChange={(e) => setSummary(e.currentTarget.value)} />
      </label>
      {state.gmail ? (
        <div className="meeting-share-field">
          <span id="meeting-share-to">{t("meetingShareTo")}</span>
          <ul className="meeting-share-chips" aria-labelledby="meeting-share-to">
            {recipients.map((r) => (
              <li className="meeting-share-chip" key={r}>{r}
                <button type="button" aria-label={t("meetingShareRemove").replace("{email}", r)}
                  onClick={() => setRecipients((list) => list.filter((x) => x !== r))}><Icon name="close" /></button>
              </li>
            ))}
          </ul>
          <input type="email" value={draft} placeholder={t("meetingShareAdd")} aria-label={t("meetingShareAdd")}
            onChange={(e) => setDraft(e.currentTarget.value)} onBlur={() => draft && add(draft)}
            onKeyDown={(e) => { if (e.key === "Enter" || e.key === ",") { e.preventDefault(); add(draft); } }} />
          {suggestion && suggested.length > 0 && (
            <div className="meeting-share-suggested">
              <span id="meeting-share-suggested">{words.suggested.replace("{title}", suggestion.title)}</span>
              <ul className="meeting-share-chips" aria-labelledby="meeting-share-suggested">
                {suggested.map((e) => (
                  <li key={e}>
                    <button type="button" className="meeting-share-chip" aria-label={words.addSuggested.replace("{email}", e)}
                      onClick={() => setRecipients((list) => [...list, e])}><Icon name="plus" />{e}</button>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      ) : state.canConnect === false ? null : <p className="meeting-share-hint">{t("meetingShareConnectGmail")} <button type="button" className="text-button" onClick={() => void connect("GMAIL")}>{words.connect}</button></p>}
      {state.slack ? (verified
        ? <SlackPicker targets={verified} value={slack} onChange={setSlack} label="meetingShareSlack" none="meetingShareSlackNone" />
        : null) : state.canConnect === false ? null : <p className="meeting-share-hint">{t("meetingShareConnectSlack")} <button type="button" className="text-button" onClick={() => void connect("SLACK")}>{words.connect}</button></p>}
      {connectError}
      {accountChanged && <p role="alert">{words.changedAccount}</p>}
      {!savedHere && (changedNotes || updatedNotes) && <p role="alert">{words.changedNotes}</p>}
      {pdfBlock(state.gmail && attachPdf ? (state.slack && slack !== null ? words.pdfAttached : words.pdfAttachedEmail) : null, sendButton)}
      {pdfChoice}
      {pdfState && state.gmail && edited && !attachPdf && <p className="meeting-share-hint">{words.attachEdited}</p>}
      {sendButton}
      {failed && !changedNotes && !updatedNotes && <p role="alert">{t("meetingShareError")}</p>}
    </section>
  );
}

export function SharePreferences({ api }: { api: MeetingSharing }) {
  const { t } = useLanguage();
  const [value, setValue] = useState<ShareSettings>();
  const [targets, setTargets] = useState<SlackTargets>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let active = true;
    api.settings().then((v) => { if (active) setValue(v); }, () => { if (active) setFailed(true); });
    api.slack().then((v) => { if (active) setTargets(v); }, () => {});
    return () => { active = false; };
  }, [api]);
  async function save(next: ShareSettings) {
    setFailed(false);
    try { setValue(await api.setSettings(next)); } catch { setFailed(true); }
  }
  const saved = value?.slackChannel;
  const visibleSlack = saved && /^[UW]/.test(saved) && targets?.me !== saved ? null : saved ?? null;
  if (!value) return failed ? <p role="alert">{t("meetingLoadError")}</p> : null;
  return (
    <section className="swift-profile-section meeting-share-settings">
      <h3 className="swift-profile-section-header">{t("meetingShareTitle")}</h3>
      <label className="settings-toggle">
        <span>{t("meetingShareAuto")}</span>
        <input type="checkbox" role="switch" checked={value.autoSend} onChange={(e) => void save({ ...value, autoSend: e.currentTarget.checked })} />
      </label>
      <Select className="swift-profile-picker" label={t("meetingShareDefault")} selectedKey={value.recipients}
        onSelectionChange={(key) => void save({ ...value, recipients: key === "me" ? "me" : "attendees" })}>
        <SelectItem id="attendees">{t("meetingShareAttendees")}</SelectItem>
        <SelectItem id="me">{t("meetingShareJustMe")}</SelectItem>
      </Select>
      {targets?.connected
        ? <SlackPicker targets={targets} value={visibleSlack} onChange={(slackChannel) => void save({ ...value, slackChannel })}
          label="meetingShareSlackDefault" none="meetingShareSlackNone" className="swift-profile-picker" />
        : <p className="settings-note">{t("meetingShareConnectSlack")}</p>}
      {failed && <p role="alert">{t("meetingShareError")}</p>}
    </section>
  );
}
