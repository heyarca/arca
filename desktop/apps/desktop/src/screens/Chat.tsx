import { lazy, memo, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { AttachMenu } from "../components/AttachMenu";
import { HighlightBar } from "../components/HighlightBar";
import { ModelPicker } from "../components/ModelPicker";
import { EmojiReactionBar } from "../components/EmojiReactionBar";
import { useSmoothText, WorkingRow } from "../components/ChatMotion";
import { WorkLog } from "../components/WorkLog";
import { ChangedFiles } from "../components/ChangedFiles";
import { brainLabel, buildHighlightRequestFor, buildReactionRequest } from "../data/brain";
import type { HighlightAction, HighlightSelection, MessageRef, ReactionEmoji, ReactionOperation } from "../data/brain";
import { arcaReaction } from "../data/reaction";
import { ChatColorSection } from "../components/ChatColorSection";
import { useTalk } from "../components/talk/useTalk";
import { TalkButton } from "../components/TalkButton";
import { Composer } from "../components/Composer";
import { FirstRunConnect, useAiStatus } from "../components/FirstRunConnect";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import { ThreadList } from "../components/ThreadList";
import type { ReactNode } from "react";
import type { ChatActivity, ChatMessage, ChatSelection, DesktopData } from "../data/contract";
import { useChat } from "../data/useChat";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import "../styles/swift-chat.css";
import "../styles/chat-motion.css";

const TerminalPanel = lazy(() => import("../components/TerminalPanel").then(m => ({ default: m.TerminalPanel })));
const MarkdownPanel = lazy(() => import("../components/MarkdownPanel").then(m => ({ default: m.MarkdownPanel })));
const NO_WORK: ChatActivity[] = [];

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

export function ChatCanvas({ data, chat, onRecord, draft, onDraftUsed, welcomeExtra }: {
  data: DesktopData; chat: ChatState; onRecord?: () => void;
  draft?: string;
  onDraftUsed?: () => void;
  /** Shown under the welcome once an AI is connected (the phone-link offer). */
  welcomeExtra?: ReactNode;
}) {
  const { lang, t } = useLanguage();
  const ai = useAiStatus(data);
  // A first message typed before any AI is connected waits here and goes out once one is.
  const [queued, setQueued] = useState<string | null>(null);
  const [initialDraft] = useState(draft);
  useEffect(() => { if (initialDraft) onDraftUsed?.(); }, [initialDraft, onDraftUsed]);
  const threadRef = useRef<HTMLElement>(null);
  const pinned = useRef(true);
  const [picker, setPicker] = useState(false);
  const [selection, setSelection] = useState<ChatSelection | undefined>(undefined);
  const savedEffort = chat.detail?.options?.find(option => /effort|reasoning/i.test(option.id))?.value;
  const fallback = useMemo(() => chat.detail ? {
    provider: chat.detail.provider, model: chat.detail.model,
    reasoningLevel: typeof savedEffort === "string" ? savedEffort : undefined,
  } : selection, [chat.detail, savedEffort, selection]);
  const talk = useTalk(data.talk, chat.viewGeneration, (text, callbacks) =>
    chat.send(text, { ...(chat.selectedId ? {} : selection), subscriptionOnly: true }, undefined, callbacks),
    chat.busy, fallback);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
  const [reactionEdits, setReactionEdits] = useState<Record<string, ReactionEmoji | null>>({});
  const reactionWrites = useRef(new Set<string>());
  useEffect(() => { reactionWrites.current = new Set(); setReactionEdits({}); }, [chat.selectedId]);
  const reactions = { ...chat.detail?.reactions, ...reactionEdits };
  const [terminal, setTerminal] = useState(false);
  const [mdFile, setMdFile] = useState<string | null>(null);
  useEffect(() => { setMdFile(null); }, [chat.selectedId]);
  // ⌘J toggles the terminal (T3).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "j") { event.preventDefault(); setTerminal((open) => !open); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  useEffect(() => { if (!notice) return; const timer = setTimeout(() => setNotice(null), 5000); return () => clearTimeout(timer); }, [notice]);
  const executeRequest = useRef<{ key: string; commandId: string; pending: boolean } | null>(null);
  async function onGesture(action: HighlightAction, highlight: HighlightSelection) {
    const name = brainLabel(ACTION_LABELS[action], lang);
    if (!data.dispatchGesture) { setNotice({ ok: false, text: t("highlightFailed").replace("{action}", name) }); return; }
    const request = buildHighlightRequestFor(action, highlight, { collectionId: "chat", commandId: crypto.randomUUID() });
    const key = JSON.stringify(request.target);
    const generation = chat.viewGeneration;
    if (action === "execute") {
      if (executeRequest.current?.key === key) {
        if (executeRequest.current.pending) return;
        request.commandId = executeRequest.current.commandId;
      }
      executeRequest.current = { key, commandId: request.commandId, pending: true };
    }
    try {
      const receipt = await data.dispatchGesture(request);
      if (!chat.isCurrentView(generation)) return;
      if (receipt.status === "rejected") throw new Error("gesture rejected");
      if (action === "execute") {
        if (!receipt.runId) throw new Error("missing Execute thread");
        executeRequest.current = null;
        void chat.openThread(receipt.runId);
        void chat.loadThreads();
        setNotice({ ok: true, text: t("executeStarted") });
      } else setNotice({ ok: true, text: t("highlightSaved").replace("{action}", name) });
    } catch {
      if (chat.isCurrentView(generation)) setNotice({ ok: false, text: t("highlightError").replace("{action}", name) });
    } finally {
      if (action === "execute" && executeRequest.current?.commandId === request.commandId) executeRequest.current.pending = false;
    }
  }
  const onReact = useCallback(async (emoji: ReactionEmoji, operation: ReactionOperation, message: MessageRef) => {
    if (!data.dispatchGesture) {
      setReactionEdits((current) => ({ ...current, [message.messageId]: operation === "add" ? emoji : null }));
      return;
    }
    if (reactionWrites.current.has(message.messageId)) return;
    const writes = reactionWrites.current;
    writes.add(message.messageId);
    try {
      const receipt = await data.dispatchGesture(buildReactionRequest(message, emoji, operation, { collectionId: "chat", commandId: crypto.randomUUID() }));
      if (receipt.status === "rejected") throw new Error("reaction rejected");
      if (writes === reactionWrites.current) setReactionEdits((current) => ({ ...current, [message.messageId]: operation === "add" ? emoji : null }));
    } catch {
      if (writes === reactionWrites.current) setNotice({ ok: false, text: t("highlightError").replace("{action}", emoji) });
    } finally { writes.delete(message.messageId); }
  }, [data, t]);
  const stored = Array.isArray(chat.messages) ? chat.messages : [];
  const lastReplies = useMemo(() => {
    const replies = new Map<string, string>();
    if (Array.isArray(chat.messages)) for (const message of chat.messages) {
      if (message.role === "assistant" && message.runId) replies.set(message.runId, message.id);
    }
    return replies;
  }, [chat.messages]);
  const projectId = chat.selectedId ? chat.detail?.projectId : chat.target.projectId;
  const project = chat.projects.find((p) => p.id === projectId);
  const waitingForWorktree = !chat.selectedId && chat.target.workspace === "worktree";
  const terminalId = waitingForWorktree ? null : chat.selectedId ?? (projectId ? `project:${projectId}` : "scratch");
  const streaming = Boolean(chat.pending && !chat.pending.failed);
  const smooth = useSmoothText(chat.pending?.markdown ?? "");
  const live: ChatMessage[] = streaming && chat.pending
    ? [...stored, { id: "pending-reply", role: "assistant", markdown: smooth, createdAt: chat.pending.createdAt }]
    : stored;
  const selected = chat.selectedId && Array.isArray(chat.threads) ? chat.threads.find(({ id }) => id === chat.selectedId) : undefined;
  const thread: ThreadView | undefined = chat.selectedId && live.length > 0
    ? { id: chat.selectedId, title: selected?.title || t("newChat"), messages: live }
    : undefined;
  const mood = streaming ? "thinking" : "idle";
  // Work rows by run, shown above the reply of that run; the turn in flight shows its own rows.
  const byRun = useMemo(() => {
    const groups = new Map<string, ChatActivity[]>();
    for (const row of chat.activity) {
      if (!row.runId) continue;
      const group = groups.get(row.runId);
      if (group) group.push(row);
      else groups.set(row.runId, [row]);
    }
    return groups;
  }, [chat.activity]);
  // Stay pinned to the bottom only while the reader is there.
  const onScroll = () => { const el = threadRef.current; if (el) pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48; };
  useLayoutEffect(() => {
    const el = threadRef.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [live.length, smooth, chat.pending?.activity.length, chat.selectedId]);
  useEffect(() => { pinned.current = true; }, [chat.selectedId]);
  useEffect(() => {
    if (!queued || ai.ready !== true || !selection || chat.selectedId) return;
    setQueued(null);
    void chat.send(queued, selection);
  }, [queued, ai.ready, selection, chat]);
  async function fixInFolder() {
    const project = await chat.addProject?.().catch(() => null);
    if (project) void chat.send(t("firstChipFixPrompt"), selection);
  }
  function submitDraft(text: string) {
    pinned.current = true;
    if (ai.ready !== true && !chat.selectedId) { setQueued(text.trim()); return Promise.resolve(true); }
    return new Promise<boolean>((resolve) => {
      void chat.send(text, selection, undefined, { onAccepted: () => resolve(true) })
        .then(() => resolve(false));
    });
  }
  const openThread = chat.openThread;
  return (<>
    <section className="chat-canvas" data-talk-phase={talk.phase ?? undefined} aria-label={t("chat")} data-detail={Boolean(thread)}>
      <header className="chat-canvas-header">
        <div className="chat-header-leading">{thread && <button type="button" className="button detail-back" onClick={chat.newChat}><Icon name="back" />{t("back")}</button>}</div>
        {thread && <div className="chat-header-identity"><CharacterButton size="avatar" mood={mood} /><span className="name-capsule">{t("product")}</span></div>}
        <div className="chat-header-tools">
          {thread && <button type="button" className="button new-chat-header" onClick={chat.newChat}>{t("newChat")}</button>}
        </div>
      </header>
      {chat.messages === "error" ? <div className="chat-welcome" role="alert"><p>{t("loadError")}</p><button className="button" type="button" onClick={() => { if (chat.selectedId) void chat.openThread(chat.selectedId); }}>{t("tryAgain")}</button></div>
        : thread ? <article ref={threadRef} onScroll={onScroll} className="thread swift-chat-thread" aria-busy={streaming} data-thread-id={thread.id}><h2 className="visually-hidden">{thread.title}</h2>
          <ol className="thread-messages">{thread.messages.map((message, i) => {
            const previous = thread.messages[i - 1];
            const showTime = !previous || new Date(message.createdAt).getTime() - new Date(previous.createdAt).getTime() >= 30 * 60 * 1000
              || new Date(message.createdAt).toDateString() !== new Date(previous.createdAt).toDateString();
            const pendingReply = message.id === "pending-reply";
            const runId = message.runId;
            const lastOfRun = runId && lastReplies.get(runId) === message.id;
            const work = pendingReply ? chat.pending?.activity ?? NO_WORK : message.role === "assistant" && runId && lastOfRun ? byRun.get(runId) ?? NO_WORK : NO_WORK;
            return <MessageRow key={message.id} message={message} threadId={thread.id} showTime={showTime}
              work={work} reaction={reactions[message.id] ?? null} data={data} onReact={onReact}
              onOpenFile={data.readMarkdownFile ? setMdFile : undefined} openThread={openThread} />;
          })}</ol>
          {chat.running && !chat.pending && <WorkingRow since={chat.detail?.updatedAt ?? ""} />}
          {chat.detail && chat.detail.id === thread.id && <ChangedFiles key={thread.id} data={data} thread={chat.detail} streaming={streaming} onOpenFile={data.readMarkdownFile ? setMdFile : undefined}
            folder={chat.detail.worktreePath ?? chat.projects.find((p) => p.id === chat.detail!.projectId)?.workspaceRoot ?? null} />}
          <HighlightBar container={threadRef} onGesture={(action, highlight) => { void onGesture(action, highlight); }} />
        </article> : <div className="chat-welcome">
          <div className="chat-hero"><span className="companion-glow" aria-hidden="true" /><CharacterButton size="hero" mood={mood} /></div>
          <div className="chat-greeting"><h1>{t(greeting(new Date().getHours()))}</h1><p>{t("chatWelcomeDetail")}</p></div>
          {ai.ready === true ? <>
            <RunsIn chat={chat} />
            <div className="starter-prompts">
              {chat.addProject && <button type="button" disabled={!selection} onClick={() => void fixInFolder()}>{t("firstChipFix")}</button>}
              <button type="button" disabled={!selection} onClick={() => { void chat.send(t("firstChipPlanPrompt"), selection); }}>{t("firstChipPlan")}</button>
              <button type="button" disabled={!selection} onClick={() => { void chat.send(t("firstChipTalkPrompt"), selection); }}>{t("firstChipTalk")}</button>
            </div>
            {welcomeExtra}
          </> : <FirstRunConnect data={data} ai={ai} queued={queued} />}
        </div>}
      <div className="chat-composer-area">
        {notice && <p className={`chat-notice${notice.ok ? "" : " chat-notice--failed"}`} role={notice.ok ? "status" : "alert"}>{notice.text}</p>}
        {talk.error && <p role="alert" className="chat-send-error">{t(({ mic: "talkMicError", voice: "talkVoiceError", provider: "talkProviderError" } as const)[talk.error])}</p>}
        <Composer initialDraft={initialDraft} voiceDraft={talk.phase ? talk.draft : undefined} onSend={submitDraft} disabled={chat.busy}
          leading={<><AttachMenu />
            <button type="button" className="composer-round" aria-label={t("terminalToggle")} title={t("terminalToggle")} aria-pressed={terminal} onClick={() => setTerminal(!terminal)}><Icon name="terminal" /></button></>}
          trailing={<>
            <ModelPicker data={data} threadId={chat.selectedId} thread={selected || undefined} open={picker} onOpenChange={setPicker} onSelection={setSelection} />
            {onRecord && <button type="button" className="composer-round" aria-label={t("composerRecord")} title={t("composerRecord")} onClick={onRecord}><Icon name="mic" /></button>}
            {data.talk && <TalkButton talk={talk} disabled={chat.busy} />}
          </>}
          stop={chat.busy && chat.stop ? () => { void chat.stop!(); } : undefined} />
        {!talk.error && chat.pending?.failed && <p className="chat-send-error" role="alert">{t(chat.pending.creationFailed ? "chatCreateError" : "chatSendError")}</p>}
      </div>
      {terminal && <Suspense fallback={null}><TerminalPanel key={terminalId} data={data} threadId={terminalId} onClose={() => setTerminal(false)}
        folder={waitingForWorktree ? null : chat.detail?.worktreePath ?? project?.workspaceRoot ?? null} /></Suspense>}
    </section>
    {mdFile && chat.selectedId && <Suspense fallback={null}><MarkdownPanel key={mdFile} data={data} path={mdFile} threadId={chat.selectedId} onClose={() => setMdFile(null)} onOpenFile={setMdFile} /></Suspense>}
  </>);
}

const MessageRow = memo(function MessageRow({ message, threadId, showTime, work, reaction, data, onReact, onOpenFile, openThread }: {
  message: ChatMessage; threadId: string; showTime: boolean; work: ChatActivity[]; reaction: ReactionEmoji | null;
  data: DesktopData; onReact: (emoji: ReactionEmoji, operation: ReactionOperation, message: MessageRef) => void;
  onOpenFile?: (path: string) => void; openThread: (id: string) => void;
}) {
  const { lang, t } = useLanguage();
  const pendingReply = message.id === "pending-reply";
  const fresh = pendingReply || message.id.startsWith("sending-");
  const ref = { threadId, messageId: message.id, sourceRevision: message.revision ?? message.createdAt };
  return <li data-role={message.role} data-fresh={fresh || undefined}>
    {showTime && !pendingReply && <time className="chat-time" dateTime={message.createdAt}>{dateAndTime(message.createdAt, lang)}</time>}
    {work.length > 0 && <WorkLog rows={work} running={pendingReply} onOpenThread={openThread} />}
    {pendingReply && !message.markdown ? <WorkingRow since={message.createdAt} />
      : <>
        <div className="chat-bubble" data-streaming={pendingReply || undefined}><span className="visually-hidden">{t(message.role === "user" ? "me" : "product")}</span>
          <div data-message-id={message.id} data-thread-id={threadId} data-source-revision={ref.sourceRevision} data-message-text={message.markdown}><MarkdownContent source={message.markdown} variant="chat" data={data} onOpenFile={onOpenFile} /></div>
        </div>
        {message.role === "user" && <span className="arca-reaction" data-fresh={fresh || undefined} role="img" aria-label={t("chatReacted").replace("{emoji}", arcaReaction(message.markdown))}>{arcaReaction(message.markdown)}</span>}
        {pendingReply && <WorkingRow since={message.createdAt} />}
        {message.role === "assistant" && !pendingReply && <div className="assistant-actions"><EmojiReactionBar message={ref} active={reaction} visible={Boolean(reaction)} onReact={onReact} /></div>}
      </>}
  </li>;
});

/// Where a new chat runs: the chosen project's folder or a new worktree of it, else Scratch.
function RunsIn({ chat }: { chat: ChatState }) {
  const { t } = useLanguage();
  const project = chat.projects.find(({ id }) => id === chat.target.projectId);
  if (!project) return chat.projects.length ? <p className="runs-in">{t("runsIn")} <b>{t("projectScratch")}</b></p> : null;
  return <div className="runs-in"><span>{t("runsIn")}</span><b title={project.workspaceRoot}>{project.title}</b>
    <span role="radiogroup" aria-label={t("runsIn")}>{(["folder", "worktree"] as const).map((w) =>
      <button key={w} type="button" role="radio" disabled={w === "worktree" && !project.canWorktree} aria-checked={chat.target.workspace === w} onClick={() => chat.setWorkspace(w)}>{t(w === "folder" ? "runInFolder" : "runInWorktree")}</button>)}</span></div>;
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
