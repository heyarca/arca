import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { AttachMenu } from "../components/AttachMenu";
import { HighlightBar } from "../components/HighlightBar";
import { ModelPicker } from "../components/ModelPicker";
import { brainLabel, buildHighlightRequestFor } from "../data/brain";
import type { GestureReceipt, GestureRequest, HighlightAction, HighlightSelection } from "../data/brain";
import { ChatColorSection } from "../components/ChatColorSection";
import { useTalk } from "../components/talk/useTalk";
import { TalkButton } from "../components/TalkButton";
import { Composer } from "../components/Composer";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import { ThreadList } from "../components/ThreadList";
import type { ChatMessage, ChatSelection, DesktopData } from "../data/contract";
import { useChat } from "../data/useChat";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import "../styles/swift-chat.css";

function greeting(hour: number) {
  return hour >= 5 && hour < 11 ? "goodMorning" : hour < 17 && hour >= 11 ? "goodAfternoon"
    : hour >= 17 && hour < 22 ? "goodEvening" : "goodNight";
}

type ThreadView = { id: string; title: string; messages: ChatMessage[] };
type ChatState = ReturnType<typeof useChat>;

/** The chat screen on its own (thread list beside the canvas); the app shell puts the list in the sidebar. */
export function Chat({ data }: { data: DesktopData }) {
  const chat = useChat(data);
  return (
    <div className="swift-chat">
      <ThreadList chat={chat} active onOpen={(id) => { if (id) void chat.openThread(id); else chat.newChat(); }} />
      <ChatCanvas data={data} chat={chat} />
    </div>
  );
}

const ACTION_LABELS = { remember: "highlightRemember", taste: "highlightTaste", execute: "highlightExecute" } as const;
// The engine worker adds `dispatchGesture` (POST /v3/gestures, the BrainData member) to DesktopData;
// until then a highlight reports that it could not be saved instead of claiming success.
type GestureCapable = DesktopData & { dispatchGesture?: (request: GestureRequest) => Promise<GestureReceipt> };

export function ChatCanvas({ data, chat, onRecord }: { data: DesktopData; chat: ChatState; onRecord?: () => void }) {
  const { lang, t } = useLanguage();
  const threadRef = useRef<HTMLElement>(null);
  const [picker, setPicker] = useState(false);
  const [selection, setSelection] = useState<ChatSelection | undefined>(undefined);
  const talk = useTalk(data.talk, chat.viewGeneration, {
    send: (text, delta) => chat.send(text, { ...selection, subscriptionOnly: true }, delta),
    interrupt: () => { if (chat.busy) void chat.stop?.().catch(() => {}); },
  }, chat.busy);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
  useEffect(() => { if (!notice) return; const timer = setTimeout(() => setNotice(null), 5000); return () => clearTimeout(timer); }, [notice]);
  async function onGesture(action: HighlightAction, selection: HighlightSelection) {
    const name = brainLabel(ACTION_LABELS[action], lang);
    const dispatch = (data as GestureCapable).dispatchGesture;
    if (!dispatch) { setNotice({ ok: false, text: t("highlightFailed").replace("{action}", name) }); return; }
    try {
      const receipt = await dispatch.call(data, buildHighlightRequestFor(action, selection, { collectionId: "chat", commandId: crypto.randomUUID() }));
      setNotice(receipt.status === "rejected" ? { ok: false, text: t("highlightError").replace("{action}", name) } : { ok: true, text: t("highlightSaved").replace("{action}", name) });
    } catch {
      setNotice({ ok: false, text: t("highlightError").replace("{action}", name) });
    }
  }
  const stored = Array.isArray(chat.messages) ? chat.messages : [];
  const live: ChatMessage[] = chat.pending && !chat.pending.failed
    ? [...stored, { id: "pending-reply", role: "assistant", markdown: chat.pending.markdown, createdAt: chat.pending.createdAt }]
    : stored;
  const selected = chat.selectedId && Array.isArray(chat.threads) ? chat.threads.find(({ id }) => id === chat.selectedId) : undefined;
  const thread: ThreadView | undefined = chat.selectedId && live.length > 0
    ? { id: chat.selectedId, title: selected?.title || t("newChat"), messages: live }
    : undefined;
  const mood = chat.pending && !chat.pending.failed ? "thinking" : "idle";
  return (
    <section className="chat-canvas" data-talk-phase={talk.phase ?? undefined} aria-label={t("chat")} data-detail={Boolean(thread)}>
      <header className="chat-canvas-header">
        <div className="chat-header-leading">{thread && <button type="button" className="button detail-back" onClick={chat.newChat}><Icon name="back" />{t("back")}</button>}</div>
        {thread && <div className="chat-header-identity"><CharacterButton size="avatar" mood={mood} /><span className="name-capsule">{t("product")}</span></div>}
        <div className="chat-header-tools">
          {thread && <button type="button" className="button new-chat-header" onClick={chat.newChat}>{t("newChat")}</button>}
        </div>
      </header>
      {chat.messages === "error" ? <div className="chat-welcome" role="alert"><p>{t("loadError")}</p><button className="button" type="button" onClick={() => { if (chat.selectedId) void chat.openThread(chat.selectedId); }}>{t("tryAgain")}</button></div>
        : thread ? <article ref={threadRef} className="thread swift-chat-thread" aria-busy={Boolean(chat.pending)} data-thread-id={thread.id}><h2 className="visually-hidden">{thread.title}</h2>
          <ol className="thread-messages">{thread.messages.map((message, i) => {
            const previous = thread.messages[i - 1];
            const showTime = !previous || new Date(message.createdAt).getTime() - new Date(previous.createdAt).getTime() >= 30 * 60 * 1000
              || new Date(message.createdAt).toDateString() !== new Date(previous.createdAt).toDateString();
            const thinking = message.id === "pending-reply" && !message.markdown;
            return <li key={message.id} data-role={message.role}>
              {showTime && !thinking && <time className="chat-time" dateTime={message.createdAt}>{dateAndTime(message.createdAt, lang)}</time>}
              <div className="chat-bubble"><span className="visually-hidden">{t(message.role === "user" ? "me" : "product")}</span>
                {thinking ? <p className="chat-thinking">{t("chatThinking")}</p>
                  : <div data-message-id={message.id} data-thread-id={thread.id} data-source-revision={message.createdAt}><MarkdownContent source={message.markdown} variant="chat" data={data} /></div>}
              </div>
            </li>;
          })}</ol>
          <HighlightBar container={threadRef} onGesture={(action, selection) => { void onGesture(action, selection); }} />
        </article> : <div className="chat-welcome">
          <div className="chat-hero"><span className="companion-glow" aria-hidden="true" /><CharacterButton size="hero" mood={mood} /></div>
          <div className="chat-greeting"><h1>{t(greeting(new Date().getHours()))}</h1><p>{t("chatWelcomeDetail")}</p></div>
          <div className="starter-prompts">{(["chatPromisePrompt", "chatCallsPrompt", "chatTomorrowPrompt"] as const).map((key) => <button type="button" key={key} onClick={() => { void chat.send(t(key), selection); }}>{t(key)}</button>)}</div>
        </div>}
      <div className="chat-composer-area">
        {notice && <p className={`chat-notice${notice.ok ? "" : " chat-notice--failed"}`} role={notice.ok ? "status" : "alert"}>{notice.text}</p>}
        {talk.error && <p role="alert" className="chat-send-error">{t(({ mic: "talkMicError", voice: "talkVoiceError", provider: "talkProviderError" } as const)[talk.error])}</p>}
        <Composer voiceDraft={talk.phase ? talk.draft : undefined} onSend={(text) => { void chat.send(text, selection); }} disabled={chat.busy}
          leading={<AttachMenu />}
          trailing={<>
            <ModelPicker data={data} threadId={chat.selectedId} thread={selected || undefined} open={picker} onOpenChange={setPicker} onSelection={setSelection} />
            {onRecord && <button type="button" className="composer-round" aria-label={t("composerRecord")} title={t("composerRecord")} onClick={onRecord}><Icon name="mic" /></button>}
            {data.talk && <TalkButton talk={talk} disabled={chat.busy} />}
          </>}
          stop={chat.busy && chat.stop ? () => { void chat.stop!(); } : undefined} />
        {!talk.error && chat.pending?.failed && <p className="chat-send-error" role="alert">{t("chatSendError")}</p>}
      </div>
    </section>
  );
}

/** The character at the top of the chat: pressing it opens the color editor anchored below it. */
function CharacterButton({ size, mood }: { size: "hero" | "avatar"; mood: "idle" | "thinking" }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  const wrapper = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<{ top: number; left: number } | null>(null);
  // Fixed under the character, so the scrolling welcome area never clips it.
  useLayoutEffect(() => {
    if (!open) return;
    const measure = () => {
      const box = trigger.current?.getBoundingClientRect();
      if (!box) return;
      // Below the character when it fits; otherwise slide up over it, staying on screen.
      const height = panel.current?.offsetHeight ?? 0;
      setPlace({ top: Math.max(16, Math.min(box.bottom + 8, window.innerHeight - height - 16)), left: box.left + box.width / 2 });
    };
    measure();
    const frame = requestAnimationFrame(measure);
    window.addEventListener("resize", measure);
    return () => { cancelAnimationFrame(frame); window.removeEventListener("resize", measure); };
  }, [open]);
  useEffect(() => {
    if (!open) return;
    panel.current?.querySelector<HTMLInputElement>("input:checked")?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      setOpen(false);
      trigger.current?.focus();
    }
    function onPointer(event: PointerEvent) {
      if (!wrapper.current?.contains(event.target as Node)) setOpen(false);
    }
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPointer);
    return () => { window.removeEventListener("keydown", onKey); window.removeEventListener("pointerdown", onPointer); };
  }, [open]);
  return (
    <div className="character-anchor" ref={wrapper} data-size={size}>
      <button ref={trigger} type="button" className="character-button" aria-label={t("characterEditorOpen")} title={t("characterEditorOpen")}
        aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen(!open)}>
        <ArcaPet size={size} mood={mood} />
      </button>
      {open && <div ref={panel} className="character-popover" role="dialog" aria-label={t("characterEditor")}
        style={place ? { top: place.top, left: place.left, maxHeight: "calc(100vh - 32px)" } : undefined}>
        <header className="character-popover-header">
          <h2>{t("characterEditor")}</h2>
          <button type="button" className="icon-button subtle" aria-label={t("closeSheet")} onClick={() => { setOpen(false); trigger.current?.focus(); }}><Icon name="close" /></button>
        </header>
        <ChatColorSection compact />
      </div>}
    </div>
  );
}
