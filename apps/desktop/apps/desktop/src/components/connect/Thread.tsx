import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArcaAvatar } from "../arcaWear";
import { Icon } from "../Icon";
import { ArcaCard, AttachmentChip, ReactionGlyph } from "./Cards";
import { ShareMenu, StagedCard } from "./ShareMenu";
import type { ShareSources } from "./ShareMenu";
import { REACTIONS } from "../../data/connect";
import type { CardPayload, ConnectMessage, Conversation, Reaction } from "../../data/connect";
import { useCopy } from "../../strings/connectCopy";
import type { CopyKey } from "../../strings/connectCopy";
import { useLanguage } from "../../strings/language";

const REACTION_LABEL: Record<Reaction, CopyKey> = { heart: "reactHeart", thumb: "reactThumb", spark: "reactSpark", laugh: "reactLaugh" };
const RECEIPT_LABEL = { sent: "sent", delivered: "delivered", read: "read" } as const satisfies Record<string, CopyKey>;
/** Messages within this many minutes of each other, from the same side, form one run of bubbles. */
const RUN_MINUTES = 6;

const localDay = (iso: string) => { const at = new Date(iso); return `${at.getFullYear()}-${at.getMonth()}-${at.getDate()}`; };
export function joinsPrevious(messages: ConnectMessage[], index: number): boolean {
  const previous = messages[index - 1];
  const current = messages[index]!;
  return Boolean(previous && previous.from === current.from && localDay(previous.at) === localDay(current.at)
    && Date.parse(current.at) - Date.parse(previous.at) < RUN_MINUTES * 60_000);
}

export type ThreadProps = {
  conversation: Conversation;
  /** Sample chats can be read and explored, but nothing is delivered. */
  readOnly: boolean;
  now: Date;
  sources: ShareSources;
  onSend: (outgoing: { text?: string; card?: CardPayload }) => Promise<boolean>;
  onReact: (messageId: string, reaction: Reaction | null) => void;
  onOpenCard: () => void;
  onBack?: () => void;
  /** Asks my Arca (the local engine). Resolves with text; the screen never sends it. */
  ask: (kind: "draft" | "summary") => Promise<string>;
  sendFailed: boolean;
};

export function Thread({ conversation, readOnly, now, sources, onSend, onReact, onOpenCard, onBack, ask, sendFailed }: ThreadProps) {
  const copy = useCopy();
  const { lang, t } = useLanguage();
  const { peer, messages } = conversation;
  const scroller = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState("");
  const [staged, setStaged] = useState<CardPayload | null>(null);
  const [sharing, setSharing] = useState(false);
  const [asking, setAsking] = useState(false);
  const [assist, setAssist] = useState<{ status: "working" } | { status: "failed" } | { status: "summary"; text: string } | { status: "draft" } | null>(null);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const [sending, setSending] = useState(false);

  // A new conversation starts with its own empty composer.
  useEffect(() => { setText(""); setStaged(null); setSharing(false); setAsking(false); setAssist(null); setMenuFor(null); }, [conversation.id]);
  // Stay at the newest message when the thread opens or a message arrives.
  useLayoutEffect(() => { const el = scroller.current; if (el) el.scrollTop = el.scrollHeight; }, [conversation.id, messages.length, conversation.typing]);
  useLayoutEffect(() => {
    const el = field.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 132)}px`;
  }, [text]);

  const canSend = !readOnly && !sending && (text.trim().length > 0 || staged !== null);
  async function send() {
    if (!canSend) return;
    setSending(true);
    const ok = await onSend({ ...(text.trim() ? { text: text.trim() } : {}), ...(staged ? { card: staged } : {}) });
    setSending(false);
    if (ok) { setText(""); setStaged(null); setAssist(null); }
  }
  async function runAssist(kind: "draft" | "summary") {
    setAsking(false);
    setAssist({ status: "working" });
    try {
      const answer = await ask(kind);
      if (kind === "draft") { setText(answer); setAssist({ status: "draft" }); field.current?.focus(); }
      else setAssist({ status: "summary", text: answer });
    } catch { setAssist({ status: "failed" }); }
  }
  const dayLabel = (iso: string) => {
    const at = new Date(iso);
    const gap = Math.round((new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() - new Date(at.getFullYear(), at.getMonth(), at.getDate()).getTime()) / 86_400_000);
    if (gap === 0) return t("today");
    if (gap === 1) return t("yesterday");
    return new Intl.DateTimeFormat(lang === "ko" ? "ko-KR" : "en-US", { month: "long", day: "numeric", weekday: "short" }).format(at);
  };
  const clock = (iso: string) => new Intl.DateTimeFormat(lang === "ko" ? "ko-KR" : "en-US", { hour: "numeric", minute: "2-digit", hourCycle: "h12" }).format(new Date(iso));

  return (
    <section className="cm-thread" aria-label={peer.name}>
      <header className="cm-thread-head">
        {onBack && <button type="button" className="icon-button subtle cm-back" onClick={onBack} aria-label={copy("back")}><Icon name="back" /></button>}
        <button type="button" className="cm-head-who" onClick={onOpenCard} aria-label={copy("openCard", { name: peer.name })}>
          <ArcaAvatar wear={peer.wear} colorId={peer.color} px={40} online={peer.online} />
          <span className="cm-head-text">
            <span className="cm-head-name">{peer.name}</span>
            <span className="cm-head-sub" data-online={peer.online || undefined}>{conversation.typing ? copy("typing") : peer.online ? copy("online") : copy("offline")}</span>
          </span>
        </button>
        <span className="cm-head-actions">
          <button type="button" className="cm-pill" aria-expanded={asking} onClick={() => { setAsking((open) => !open); setSharing(false); }}>
            <Icon name="sparkles" /><span>{copy("askArca")}</span></button>
          {asking && <div className="cm-ask" role="menu">
            <button type="button" role="menuitem" onClick={() => void runAssist("draft")}>{copy("draftReply")}</button>
            <button type="button" role="menuitem" onClick={() => void runAssist("summary")}>{copy("summarize")}</button>
          </div>}
        </span>
      </header>

      <div className="cm-scroll" ref={scroller} role="log" aria-label={peer.name} aria-live="polite">
        {messages.map((message, index) => {
          const joined = joinsPrevious(messages, index);
          const next = messages[index + 1];
          const endsRun = !next || !joinsPrevious(messages, index + 1);
          const newDay = index === 0 || localDay(messages[index - 1]!.at) !== localDay(message.at);
          const mine = message.from === "me";
          const mineReaction = message.reactions?.me;
          const theirReaction = message.reactions?.them;
          return (
            <Fragment key={message.id}>
              {newDay && <p className="cm-day"><span>{dayLabel(message.at)}</span></p>}
              <div className="cm-msg" data-from={message.from} data-joined={joined || undefined} data-ends={endsRun || undefined}>
                {!mine && <span className="cm-msg-avatar">{endsRun && <ArcaAvatar wear={peer.wear} colorId={peer.color} px={28} />}</span>}
                <div className="cm-msg-col">
                  <div className="cm-bubble-wrap">
                    {message.text && <p className="cm-bubble">{message.text}</p>}
                    {message.card && <ArcaCard card={message.card} />}
                    {message.attachment && <AttachmentChip attachment={message.attachment} />}
                    {!readOnly && <button type="button" className="cm-react-btn" aria-label={copy("react")} aria-expanded={menuFor === message.id}
                      onClick={() => setMenuFor((open) => open === message.id ? null : message.id)}><Icon name="plus" /></button>}
                    {menuFor === message.id && <div className="cm-react-menu" role="menu" aria-label={copy("react")}>
                      {REACTIONS.map((reaction) => <button key={reaction} type="button" role="menuitem" aria-label={copy(REACTION_LABEL[reaction])} data-on={mineReaction === reaction || undefined}
                        onClick={() => { onReact(message.id, mineReaction === reaction ? null : reaction); setMenuFor(null); }}><ReactionGlyph reaction={reaction} /></button>)}
                    </div>}
                  </div>
                  {(mineReaction || theirReaction) && <p className="cm-reactions">
                    {mineReaction && <span className="cm-reaction" data-mine="" role="img" aria-label={copy(REACTION_LABEL[mineReaction])}><ReactionGlyph reaction={mineReaction} /></span>}
                    {theirReaction && <span className="cm-reaction" role="img" aria-label={copy(REACTION_LABEL[theirReaction])}><ReactionGlyph reaction={theirReaction} /></span>}
                  </p>}
                  {endsRun && <p className="cm-meta"><time dateTime={message.at}>{clock(message.at)}</time>
                    {mine && message.receipt && <span className="cm-receipt" data-state={message.receipt}>
                      <svg viewBox="0 0 20 12" aria-hidden="true"><path d="M1.5 6.5 5 10l7-8.5" />{message.receipt !== "sent" && <path d="M8.5 9.5 10 10l7.5-8.5" />}</svg>
                      {copy(RECEIPT_LABEL[message.receipt])}</span>}
                  </p>}
                </div>
              </div>
            </Fragment>
          );
        })}
        {conversation.typing && <div className="cm-msg cm-typing" data-from="them" data-ends="" role="status" aria-label={copy("typingLabel", { name: peer.name })}>
          <span className="cm-msg-avatar"><ArcaAvatar wear={peer.wear} colorId={peer.color} px={28} /></span>
          <p className="cm-bubble cm-dots" aria-hidden="true"><i /><i /><i /></p>
        </div>}
      </div>

      {assist && <div className="cm-assist" data-status={assist.status} role="status">
        {assist.status === "working" && <p><span className="cm-spinner" aria-hidden="true" />{copy("arcaDrafting")}</p>}
        {assist.status === "failed" && <p>{copy("arcaFailed")} <button type="button" className="cm-link" onClick={() => setAssist(null)}>{copy("dismiss")}</button></p>}
        {assist.status === "draft" && <p>{copy("arcaDraftReady")} <button type="button" className="cm-link" onClick={() => setAssist(null)}>{copy("dismiss")}</button></p>}
        {assist.status === "summary" && <>
          <p className="cm-assist-title"><b>{copy("summaryTitle")}</b><span>{copy("summaryPrivate")}</span></p>
          <p className="cm-assist-text">{assist.text}</p>
          <p className="cm-assist-actions"><button type="button" className="cm-link" onClick={() => void navigator.clipboard?.writeText(assist.text)}>{copy("copy")}</button>
            <button type="button" className="cm-link" onClick={() => setAssist(null)}>{copy("dismiss")}</button></p></>}
      </div>}

      <div className="cm-composer">
        {staged && <StagedCard card={staged} onRemove={() => setStaged(null)} />}
        {sendFailed && <p className="chat-send-error" role="alert">{copy("arcaFailed")}</p>}
        {readOnly && <p className="cm-readonly">{copy("sampleNoSend")}</p>}
        <div className="cm-composer-row">
          <span className="cm-share-wrap">
            <button type="button" className="icon-button cm-attach" aria-label={copy("share")} aria-expanded={sharing} onClick={() => { setSharing((open) => !open); setAsking(false); }}><Icon name="plus" /></button>
            {sharing && <ShareMenu sources={sources} onStage={setStaged} onClose={() => setSharing(false)} />}
          </span>
          <textarea ref={field} rows={1} value={text} placeholder={copy("writeMessage")} aria-label={copy("writeMessage")}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); void send(); } }} />
          <button type="button" className="cm-send" onClick={() => void send()} disabled={!canSend} aria-label={copy("send")}><Icon name="arrow" /></button>
        </div>
      </div>
    </section>
  );
}
