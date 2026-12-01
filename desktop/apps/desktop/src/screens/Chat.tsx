import { imeActive, useRegisterCommands } from "../data/commandPalette";
import { lazy, memo, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { AttachMenu } from "../components/AttachMenu";
import { MessageAttachments } from "../components/Attachments";
import { admit, release, type ComposerAttachment } from "../data/attachments";
import { HighlightBar } from "../components/HighlightBar";
import { billingOf, ModelPicker, rememberMeteredChoice } from "../components/ModelPicker";
import { ArcaReaction } from "../components/ArcaReaction";
import { useSmoothText, WorkingRow } from "../components/ChatMotion";
import { QuestionCard } from "../components/QuestionCard";
import { WorkLog } from "../components/WorkLog";
import { UndoTurn } from "../components/UndoTurn";
import { CheckpointPanel } from "../components/CheckpointPanel";
import { ChangedFiles } from "../components/ChangedFiles";
import { brainLabel, buildHighlightRequestFor } from "../data/brain";
import type { HighlightAction, HighlightSelection } from "../data/brain";
import { arcaReaction, reactionName } from "../data/reaction";
import { ChatColorSection } from "../components/ChatColorSection";
import { useTalk } from "../components/talk/useTalk";
import { TalkButton } from "../components/TalkButton";
import { Composer } from "../components/Composer";
import { FirstRunConnect, QueuedCard, subscriptionSelection, useAiStatus, useQueuedMessage } from "../components/FirstRunConnect";
import type { QueuedMessage } from "../components/FirstRunConnect";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import { ThreadList } from "../components/ThreadList";
import type { ReactNode } from "react";
import type { ChatActivity, ChatMessage, ChatSelection, DesktopData, GitBranches } from "../data/contract";
import { useChat } from "../data/useChat";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import { BriefingAside } from "../components/BriefingMessage";
import "../styles/swift-chat.css";
import "../styles/chat-motion.css";
import "../styles/briefing.css";

const PreviewPanel = lazy(() => import("../components/PreviewPanel").then(m => ({ default: m.PreviewPanel })));
const TerminalPanel = lazy(() => import("../components/TerminalPanel").then(m => ({ default: m.TerminalPanel })));
const MarkdownPanel = lazy(() => import("../components/MarkdownPanel").then(m => ({ default: m.MarkdownPanel })));
const NO_WORK: ChatActivity[] = [];
const NO_FILES: ComposerAttachment[] = [];

function greeting(hour: number) {
  return hour >= 5 && hour < 11 ? "goodMorning" : hour < 17 && hour >= 11 ? "goodAfternoon"
    : hour >= 17 && hour < 22 ? "goodEvening" : "goodNight";
}

type ThreadView = { id: string; title: string; messages: ChatMessage[] };
type ChatState = ReturnType<typeof useChat>;

/** The chat screen on its own (thread list beside the canvas); the app shell puts the list in the sidebar. */
export function Chat({ data }: { data: DesktopData }) {
  const chat = useChat(data);
  const [draft, setDraft] = useState("");
  const consumeDraft = useCallback(() => setDraft(""), []);
  // "Ask about this": a normal new chat whose composer starts from the quoted brief.
  const askAbout = useCallback((text: string) => { chat.newChat(); setDraft(text); }, [chat]);
  return (
    <div className="swift-chat">
      <ThreadList chat={chat} active onOpen={(id) => { if (id) void chat.openThread(id); else chat.newChat(); }} />
      <ChatCanvas data={data} chat={chat} draft={draft} onDraftUsed={consumeDraft} onAskAbout={askAbout} />
    </div>
  );
}

const ACTION_LABELS = { remember: "highlightRemember", taste: "highlightTaste", execute: "highlightExecute" } as const;

const REPLIED = "arcaFirstReplyDone";
function readReplied() { try { return localStorage.getItem(REPLIED) === "1"; } catch { return false; } }

export function ChatCanvas({ data, chat, onRecord, draft, onDraftUsed, onAskAbout, welcomeExtra, owner = "local" }: {
  data: DesktopData; chat: ChatState; onRecord?: () => void;
  draft?: string;
  onDraftUsed?: () => void;
  /** Opens a normal new chat with the composer pre-filled (the briefing "Ask about this" draft). */
  onAskAbout?: (text: string) => void;
  /** Shown once Arca has replied for the first time, on the welcome and under a thread (the phone-link offer). */
  welcomeExtra?: ReactNode;
  /** Whose waiting first message this is (it is kept per owner across reloads). */
  owner?: string;
}) {
  const { lang, t } = useLanguage();
  const ai = useAiStatus(data);
  // A first message typed before any AI is connected waits here, for this owner and where it was
  // typed, and goes out once an AI that can take it is ready. It is cleared only once the server has it.
  const [queued, setQueued] = useQueuedMessage(owner, { ...chat.target, threadId: chat.selectedId });
  const [failedQueueId, setFailedQueueId] = useState<string | null>(null);
  const queueFailed = Boolean(queued && queued.id === failedQueueId);
  const [replacement, setReplacement] = useState<{ id: string; text: string; resolve: (accepted: boolean) => void } | null>(null);
  const [seed, setSeed] = useState<{ key: number; text: string } | null>(null);
  const [folderFailed, setFolderFailed] = useState(false);
  const [replied, setReplied] = useState(readReplied);
  const [initialDraft] = useState(draft);
  useEffect(() => { if (initialDraft) onDraftUsed?.(); }, [initialDraft, onDraftUsed]);
  // A draft handed over while the canvas is open (briefing "Ask about this") reseeds the composer.
  useEffect(() => {
    if (!draft || draft === initialDraft) return;
    setSeed((current) => ({ key: (current?.key ?? 0) + 1, text: draft }));
    onDraftUsed?.();
  }, [draft, initialDraft, onDraftUsed]);
  const threadRef = useRef<HTMLElement>(null);
  const pinned = useRef(true);
  const [picker, setPicker] = useState(false);
  const [picked, setPicked] = useState<{ threadId: string | null; selection: ChatSelection | undefined }>();
  const selection = picked?.threadId === chat.selectedId ? picked.selection : undefined;
  const setSelection = useCallback((selection: ChatSelection | undefined) => {
    setPicked({ threadId: chat.selectedId, selection });
  }, [chat.selectedId]);
  const savedEffort = chat.detail?.options?.find(option => /effort|reasoning/i.test(option.id))?.value;
  const fallback = useMemo(() => chat.detail ? {
    provider: chat.detail.provider, model: chat.detail.model,
    reasoningLevel: typeof savedEffort === "string" ? savedEffort : undefined,
  } : selection, [chat.detail, savedEffort, selection]);
  const talk = useTalk(data.talk, chat.viewGeneration, (text, callbacks) =>
    chat.send(text, { ...(chat.selectedId ? {} : selection), subscriptionOnly: true, talkTurn: true }, undefined, callbacks),
    chat.busy, fallback);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
  // One mode: Arca plans inline when it helps and then does the work (Min 12/01: no separate Plan mode).
  const turnSelection = (): ChatSelection => ({ ...selection, interactionMode: "default" });
  const [terminal, setTerminal] = useState(false);
  // Files waiting for the next message: picked, pasted (⌘V) or dropped anywhere on the chat. Each
  // owner and thread (a new chat: its project and workspace) keeps its own, so a switch never
  // carries files into another conversation.
  const draftScope = JSON.stringify([owner, ...(chat.selectedId ? ["thread", chat.selectedId] : ["new", chat.target.projectId, chat.target.workspace])]);
  const [drafts, setDrafts] = useState<Record<string, ComposerAttachment[]>>({});
  const attachments = drafts[draftScope] ?? NO_FILES;
  const attachmentsRef = useRef(attachments);
  attachmentsRef.current = attachments;
  const [dropping, setDropping] = useState(false);
  // The reserved Briefings conversation is read-only: no sends, no project or thread mutations.
  const briefing = chat.detail?.briefing === true;
  const canAttach = Boolean(data.attachmentUrl) && !briefing;
  const attach = useCallback((files: File[]) => {
    const { added, refusal } = admit(attachmentsRef.current, files);
    if (added.length) setDrafts((current) => ({ ...current, [draftScope]: [...(current[draftScope] ?? []), ...added] }));
    if (refusal) setNotice({ ok: false, text: t(refusal.reason).replace("{name}", refusal.name) });
  }, [t, draftScope]);
  const removeAttachment = useCallback((key: string) => setDrafts((current) => {
    const list = current[draftScope] ?? [];
    release(list.filter((item) => item.key === key));
    return { ...current, [draftScope]: list.filter((item) => item.key !== key) };
  }), [draftScope]);
  /** Drops sent files from whichever draft they were in (a new chat becomes a thread on send). */
  const dropSent = useCallback((sent: Set<string>) => setDrafts((current) =>
    Object.fromEntries(Object.entries(current).map(([scope, list]) => [scope, list.filter((item) => !sent.has(item.key))]))), []);
  // One message id per draft from its first submit, so a retry of the same draft never posts twice.
  const draftId = useRef<{ draft: string; id: string } | null>(null);
  const [mdFile, setMdFile] = useState<string | null>(null);
  const [diffPanel, setDiffPanel] = useState<{ thread: string; run: string | null } | null>(null);
  const [restore, setRestore] = useState<
    | { type: "pending" | "paused"; thread: string; run: string; request: string; revision: number }
    | { type: "notice"; thread: string; key: "undoFailed" | "undoPartial" | "undoDone" | "undoRefreshError"; revision: number }
    | null
  >(null);
  const { refresh, viewGeneration } = chat;
  useEffect(() => {
    if (restore?.type !== "pending" || restore.thread !== chat.selectedId || !data.revertStatus) return;
    const { thread, run, request, revision } = restore;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    const readStatus = data.revertStatus;
    const check = async () => {
      try {
        const { status } = await readStatus(thread, run, request);
        if (cancelled) return;
        if (status === "pending") {
          timer = setTimeout(() => void check(), 500);
          return;
        }
        let key: "undoFailed" | "undoPartial" | "undoDone" | "undoRefreshError" = "undoFailed";
        if (status === "restored" || status === "partial") {
          key = status === "restored" ? "undoDone" : "undoPartial";
          try { await refresh(thread); } catch { key = "undoRefreshError"; }
        }
        if (!cancelled) {
          setRestore({ type: "notice", thread, key, revision: revision + 1 });
        }
      } catch {
        if (!cancelled) setRestore({ ...restore, type: "paused" });
      }
    };
    void check();
    return () => { cancelled = true; clearTimeout(timer); };
  }, [restore, data.revertStatus, chat.selectedId, refresh, viewGeneration]);
  function showDiff(id: string, run: string | null) { setMdFile(null); setPreview(null); setDiffPanel({ thread: id, run }); }
  const showMarkdown = useCallback((path: string) => { setDiffPanel(null); setMdFile(path); }, []);
  useEffect(() => { setMdFile(null); setPreview(null); setDiffPanel(null); setRestore(null); }, [owner, chat.selectedId, chat.target.projectId]);
  // ⌘J toggles the terminal (T3); never in the read-only Briefings thread.
  useEffect(() => {
    if (briefing) return;
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "j") { event.preventDefault(); setTerminal((open) => !open); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [briefing]);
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
  const stored = Array.isArray(chat.messages) ? chat.messages : [];
  // The folder a turn can change: the thread's worktree or its project. A plain chat has neither.
  const threadFolder = chat.detail?.worktreePath ?? chat.projects.find((p) => p.id === chat.detail?.projectId)?.workspaceRoot ?? null;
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
  const [preview, setPreview] = useState<{ context: string; url: string } | null>(null);
  const terminalContext = JSON.stringify([owner, terminalId]);
  const openPreview = (url: string) => { setMdFile(null); setDiffPanel(null); setPreview({ context: terminalContext, url }); };
  const streaming = Boolean(chat.pending && !chat.pending.failed);
  const smooth = useSmoothText(chat.pending?.markdown ?? "");
  const live: ChatMessage[] = streaming && chat.pending && !chat.following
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
  }, [live.length, smooth, chat.pending?.activity.length, chat.detail?.pendingQuestions?.length, chat.selectedId]);
  useEffect(() => { pinned.current = true; }, [chat.selectedId]);
  // The first successful reply unlocks the phone offer, here and in every later chat.
  const hasReply = Array.isArray(chat.messages) && chat.messages.some(m => m.role === "assistant");
  useEffect(() => {
    if (!hasReply || replied) return;
    setReplied(true);
    try { localStorage.setItem(REPLIED, "1"); } catch { /* this session only */ }
  }, [hasReply, replied]);
  // Suggestions and automatic draft delivery use subscriptions only.
  const chipSelection = subscriptionSelection(ai.providers, selection);
  const bindingOf = (item: QueuedMessage) => item.driver || item.provider ? { driver: item.driver, provider: item.provider } : undefined;
  const queuedSubscription = queued ? subscriptionSelection(ai.providers, selection, bindingOf(queued)) : undefined;
  const manualQueuedSelection = queuedSubscription ?? (queued ? (selection?.allowMetered ? selection : chipSelection) : undefined);
  const queueSending = useRef<string | null>(null);
  const sendQueued = useCallback(async (item: QueuedMessage, explicit: boolean) => {
    if (queueSending.current) return;
    const chosen = explicit ? manualQueuedSelection : subscriptionSelection(ai.providers, selection, bindingOf(item));
    if (!chosen) return;
    queueSending.current = item.id;
    setFailedQueueId(null);
    try {
      let createdThread: string | undefined;
      const ok = await chat.send(item.text, chosen, undefined, {
        messageId: item.id,
        where: { projectId: item.projectId, workspace: item.workspace, baseRef: item.baseRef ?? null, threadId: item.threadId },
        onCreated: (threadId) => {
          createdThread = threadId;
          rememberMeteredChoice(threadId, chosen);
          setQueued({ ...item, threadId }, threadId);
          setQueued(current => current?.id === item.id ? null : current);
        },
        onSaved: () => setQueued(current => current?.id === item.id ? null : current, createdThread),
      });
      if (!ok) setFailedQueueId(item.id);
    } finally { queueSending.current = null; }
  }, [ai.providers, selection, manualQueuedSelection, chat, setQueued]);
  // Which AI the waiting message goes to, and how it is paid for, shown before it goes out.
  const queuedVia = (() => {
    if (!queued) return null;
    const bound = bindingOf(queued);
    const chosen = manualQueuedSelection;
    // Before the AI it waits for is signed in, the card names it; billing shows once the engine reports it.
    const provider = chosen ? ai.providers.find((p) => p.id === chosen.provider)
      : bound && ai.providers.find((p) => bound.provider ? p.id === bound.provider : (p.driver ?? p.id) === bound.driver);
    if (!provider) return null;
    const model = chosen ? provider.models.find((m) => m.id === chosen.model) : undefined;
    return { name: provider.name, billing: chosen ? billingOf(provider, model?.name) : null, connected: Boolean(chosen) };
  })();
  useEffect(() => {
    if (!queued || queueFailed || ai.ready !== true || chat.busy) return;
    void sendQueued(queued, false);
  }, [queued, queueFailed, ai.ready, chat.busy, sendQueued]);
  async function fixInFolder() {
    setFolderFailed(false);
    let project;
    try { project = await chat.addProject?.(); } catch { setFolderFailed(true); return; }
    // A cancelled folder picker says nothing.
    if (project) void chat.send(t("firstChipFixPrompt"), chipSelection);
  }
  function editQueued() {
    if (!queued) return;
    setSeed(current => ({ key: (current?.key ?? 0) + 1, text: queued.text }));
    setQueued(null);
    setFailedQueueId(null);
  }
  function submitDraft(text: string, steer = false) {
    pinned.current = true;
    const files = attachmentsRef.current;
    if ((ai.ready !== true || (ai.providers.length > 0 && !chipSelection && !selection?.allowMetered)) && !chat.busy) {
      // The waiting first message is kept across reloads as text; files cannot wait with it.
      if (files.length) { setNotice({ ok: false, text: t("attachNeedsAi") }); return Promise.resolve(false); }
      const item: QueuedMessage = {
        id: crypto.randomUUID(), text: text.trim(), projectId: chat.target.projectId, workspace: chat.target.workspace, threadId: chat.selectedId,
        ...(chat.target.workspace === "worktree" && chat.target.baseRef ? { baseRef: chat.target.baseRef } : {}),
        ...(ai.attempt ? { driver: ai.attempt.driver, ...(ai.attempt.provider ? { provider: ai.attempt.provider } : {}) } : {}),
      };
      // A second message never silently replaces the first: ask, and keep it in the composer until answered.
      if (queued && queued.text !== item.text) {
        replacement?.resolve(false);
        return new Promise<boolean>((resolve) => setReplacement({ id: queued.id, text: item.text, resolve: (accepted) => {
          setReplacement(null);
          if (accepted) { setQueued(item); setFailedQueueId(null); }
          resolve(accepted);
        } }));
      }
      if (!queued) { setQueued(item); setFailedQueueId(null); }
      return Promise.resolve(true);
    }
    const followUp: "steer" | "queue" | undefined = chat.busy && data.sendFollowUp ? (steer ? "steer" : "queue") : undefined;
    const draft = JSON.stringify([draftScope, followUp ?? "send", text, files.map((item) => item.key)]);
    if (draftId.current?.draft !== draft) draftId.current = { draft, id: crypto.randomUUID() };
    const messageId = draftId.current.id;
    return new Promise<boolean>((resolve) => {
      // ponytail: sent previews stay as blob URLs until reload (the sending bubble shows them); revoke on send if memory matters.
      const sent = new Set(files.map((item) => item.key));
      const chosen = turnSelection();
      void chat.send(text, chosen, undefined, { followUp, attachments: files, messageId,
        onCreated: (threadId) => rememberMeteredChoice(threadId, chosen),
        onAccepted: () => {
          if (draftId.current?.id === messageId) draftId.current = null;
          dropSent(sent);
          resolve(true);
        } })
        .then(() => resolve(false));
    });
  }
  const openThread = chat.openThread;
  // "Ask about this": quote the stored brief under a divider; the question typed above it
  // is the user's own, sent from an ordinary thread. Nothing runs on its own.
  // The row is memoized; keep this handler stable across parent renders so streaming does not
// re-render every message (the latest callback still arrives through the ref).
const askAboutRef = useRef(onAskAbout);
askAboutRef.current = onAskAbout;
const askAboutMessage = useCallback((message: ChatMessage) =>
    askAboutRef.current?.(`\n---\n${message.markdown.split("\n").map((line) => `> ${line}`).join("\n")}`), []);
  const queuedRuns = stored.flatMap((m) => m.delivery === "queued" && m.runId ? [m.runId] : []);
  // `/diff` and `/commit` press the thread card's own button, so they follow its enabled state.
  const press = (command: "diff" | "commit") => {
    const button = threadRef.current?.querySelector<HTMLButtonElement>(`[data-command="${command}"]`);
    if (!button || button.disabled) { setNotice({ ok: false, text: t(command === "diff" ? "cmdDiffEmpty" : "cmdCommitEmpty") }); return; }
    button.scrollIntoView({ block: "nearest" });
    if (button.getAttribute("aria-expanded") !== "true") button.click();
  };
  // ⌘K lists what this chat can do now, the same actions the / menu runs.
  useRegisterCommands("chat", [
    { id: "terminal", label: t("cpTerminal"), shortcut: "⌘J", run: () => setTerminal((was) => !was) },
    ...(thread && data.threadDiff ? [{ id: "diff", label: t("viewDiff"), shortcut: "⌘D", run: () => press("diff"),
      enabled: () => Boolean(threadRef.current?.querySelector<HTMLButtonElement>("[data-command=\"diff\"]:not(:disabled)")) }] : []),
  ]);
  // ⌘D toggles the diff panel (T3's diff.toggle) by pressing the changed-files button; the terminal keeps its own keys, the palette and an IME keep theirs.
  useEffect(() => {
    if (briefing) return;
    const onKey = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey || event.repeat || event.key.toLowerCase() !== "d") return;
      if (imeActive(event) || document.querySelector("[data-testid=\"command-palette\"]") || (event.target as Element | null)?.closest?.(".terminal-panel")) return;
      const button = threadRef.current?.querySelector<HTMLButtonElement>("[data-command=\"diff\"]");
      if (!button || button.disabled) return;
      event.preventDefault();
      button.click();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [briefing]);
  const composerMenu = {
    data,
    scope: { threadId: chat.selectedId, projectId: chat.selectedId ? undefined : chat.target.projectId, provider: chat.selectedId ? chat.detail?.provider : selection?.provider },
    builtins: {
      new: chat.selectedId ? chat.newChat : undefined,
      "clear-queue": chat.selectedId && queuedRuns.length ? () => { for (const run of queuedRuns) void chat.updateQueued(run, { type: "cancel" }); } : undefined,
      terminal: () => setTerminal((was) => !was),
      diff: thread && data.threadDiff ? () => press("diff") : undefined,
      commit: thread && data.runGit ? () => press("commit") : undefined,
    },
  };
  return (<>
    <section className="chat-canvas" data-talk-phase={talk.phase ?? undefined} aria-label={t("chat")} data-detail={Boolean(thread)} data-dropping={dropping || undefined}
      onDragOver={canAttach ? (event) => { if (!event.dataTransfer.types.includes("Files")) return; event.preventDefault(); event.dataTransfer.dropEffect = "copy"; setDropping(true); } : undefined}
      onDragLeave={canAttach ? (event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropping(false); } : undefined}
      onDrop={canAttach ? (event) => { if (!event.dataTransfer.types.includes("Files")) return; event.preventDefault(); setDropping(false); attach([...event.dataTransfer.files]); } : undefined}>
      {dropping && <div className="chat-drop" aria-hidden="true"><span>{t("attachDrop")}</span></div>}
      {!thread && <header className="chat-canvas-header" />}
      {chat.messages === "error" ? <div className="chat-welcome" role="alert"><p>{t("loadError")}</p><button className="button" type="button" onClick={() => { if (chat.selectedId) void chat.openThread(chat.selectedId); }}>{t("tryAgain")}</button></div>
        : thread ? <article ref={threadRef} onScroll={onScroll} className="thread swift-chat-thread" aria-busy={streaming} data-thread-id={thread.id}>
          <header className="chat-canvas-header">
            <div className="chat-header-leading"><button type="button" className="button detail-back" onClick={chat.newChat}><Icon name="back" />{t("back")}</button></div>
            <div className="chat-header-identity"><CharacterButton size="avatar" mood={mood} /><span className="name-capsule">{t("product")}</span></div>
            <div className="chat-header-tools"><button type="button" className="button new-chat-header" onClick={chat.newChat}>{t("newChat")}</button></div>
          </header>
          <h2 className="visually-hidden">{thread.title}</h2>
          <ol className="thread-messages">{thread.messages.map((message, i) => {
            const previous = thread.messages[i - 1];
            const showTime = !previous || new Date(message.createdAt).getTime() - new Date(previous.createdAt).getTime() >= 30 * 60 * 1000
              || new Date(message.createdAt).toDateString() !== new Date(previous.createdAt).toDateString();
            const pendingReply = message.id === "pending-reply";
            const runId = message.runId;
            const lastOfRun = runId && lastReplies.get(runId) === message.id;
            const work = pendingReply ? chat.pending?.activity ?? NO_WORK : message.role === "assistant" && runId && lastOfRun ? byRun.get(runId) ?? NO_WORK : NO_WORK;
            return <MessageRow updateQueued={chat.updateQueued} key={message.id} message={message} threadId={thread.id} showTime={showTime}
              checkpoint={lastOfRun && runId && threadFolder && chat.detail?.checkpointTurns?.some(c => c.runId === runId) ? <div className="checkpoint-actions">
                <button className="changed-action" onClick={() => showDiff(thread.id, runId)}>{t("viewDiff")}</button>
                {data.previewRevert && data.revertTurn && data.revertStatus && <UndoTurn data={data} thread={thread.id} run={runId}
                  busy={chat.busy || (restore?.thread === thread.id && restore.type !== "notice")} isolated={Boolean(chat.detail.worktreePath)}
                  onStarted={request => {
                    if (chat.isCurrentView(chat.viewGeneration)) setRestore(previous => ({
                      type: "pending", thread: thread.id, run: runId, request, revision: previous?.revision ?? 0,
                    }));
                  }} />}
              </div> : undefined}
              work={work} data={data}
              onOpenFile={data.readMarkdownFile ? showMarkdown : undefined} openThread={openThread}
              briefingThread={briefing} onAskAbout={askAboutMessage} />;
          })}</ol>
          {chat.running && (!chat.pending || chat.following) && <WorkingRow since={chat.detail?.updatedAt ?? ""} />}
          {!briefing && data.answerQuestion && chat.detail?.id === thread.id && chat.detail.pendingQuestions?.map(q =>
            <QuestionCard key={q.requestId} request={q} onAnswer={answers => data.answerQuestion!(thread.id, q.requestId, answers)} />)}
          {replied && !streaming && welcomeExtra}
          {!briefing && chat.detail && chat.detail.id === thread.id && <ChangedFiles key={thread.id + (restore?.revision ?? 0)}
            diffOpen={diffPanel?.thread === thread.id} onViewDiff={() => diffPanel?.thread === thread.id ? setDiffPanel(null) : showDiff(thread.id, null)} data={data} thread={chat.detail} streaming={streaming} onOpenFile={data.readMarkdownFile ? showMarkdown : undefined}
            folder={threadFolder} />}
          {!briefing && <HighlightBar container={threadRef} onGesture={(action, highlight) => { void onGesture(action, highlight); }} />}
        </article> : (!chat.selectedId || (Array.isArray(chat.messages) && chat.messages.length === 0)) ? <div className="chat-welcome">
          <div className="chat-hero"><span className="companion-glow" aria-hidden="true" /><CharacterButton size="hero" mood={mood} /></div>
          <div className="chat-greeting"><h1>{t(greeting(new Date().getHours()))}</h1><p>{t("chatWelcomeDetail")}</p></div>
          {ai.ready === true ? <>
            <RunsIn data={data} chat={chat} />
            <div className="starter-prompts">
              {chat.addProject && <button type="button" disabled={!chipSelection} onClick={() => void fixInFolder()}>{t("firstChipFix")}</button>}
              <button type="button" disabled={!chipSelection} onClick={() => { void chat.send(t("firstChipPlanPrompt"), chipSelection); }}>{t("firstChipPlan")}</button>
              <button type="button" disabled={!chipSelection} onClick={() => { void chat.send(t("firstChipTalkPrompt"), chipSelection); }}>{t("firstChipTalk")}</button>
            </div>
            {folderFailed && <p className="chat-send-error" role="alert">{t("fixFolderError")}{" "}
              <button type="button" className="text-button" onClick={() => void fixInFolder()}>{t("tryAgain")}</button></p>}
            {replied && welcomeExtra}
          </> : <FirstRunConnect data={data} ai={ai} onConnect={(target) => setQueued(current => current
            ? { ...current, driver: target?.driver, provider: target?.provider } : current)} />}
        </div> : <div className="chat-transcript-loading" role="status" aria-label={t("loading")} />}
      {!briefing && <div className="chat-composer-area">
        {restore?.thread === chat.selectedId && restore.type === "notice" && <p className="chat-notice" role="status">{t(restore.key)}</p>}
        {restore?.thread === chat.selectedId && restore.type === "pending" && <p className="chat-notice" role="status">{t("undoPending")}</p>}
        {restore?.thread === chat.selectedId && restore.type === "paused" && <p className="chat-notice" role="status">{t("undoUnknown")}{" "}
          <button onClick={() => setRestore({ ...restore, type: "pending" })}>{t("undoCheck")}</button></p>}
        {notice && <p className={`chat-notice${notice.ok ? "" : " chat-notice--failed"}`} role={notice.ok ? "status" : "alert"}>{notice.text}</p>}
        {queued && <QueuedCard queued={queued} failed={queueFailed} replacement={replacement?.id === queued.id ? replacement.text : null} via={queuedVia}
          canSend={Boolean(manualQueuedSelection) && !chat.busy} onSend={() => void sendQueued(queued, true)} onEdit={editQueued}
          onCancel={() => { setQueued(null); setFailedQueueId(null); }}
          onReplace={() => replacement?.resolve(true)} onKeep={() => replacement?.resolve(false)} />}
        {ai.ready === true && ai.providers.length > 0 && !chipSelection && !selection?.allowMetered && <p className="chat-notice" role="status">{t("chatPickBilling")}</p>}
        {talk.error && <p role="alert" className="chat-send-error">{t(({ mic: "talkMicError", voice: "talkVoiceError", provider: "talkProviderError", timeout: "talkTimeout" } as const)[talk.error])}</p>}
        <Composer key={seed?.key} initialDraft={seed?.text ?? initialDraft} attachments={attachments} menu={composerMenu}
          onAttach={canAttach ? attach : undefined} onRemoveAttachment={removeAttachment} voiceDraft={talk.phase ? talk.draft : undefined} onSend={submitDraft} followUp={chat.busy && Boolean(data.sendFollowUp)}
          disabled={Boolean(chat.selectedId && !chat.detail) || (chat.busy && !data.sendFollowUp)}
          leading={<><AttachMenu onFiles={canAttach ? attach : undefined} terminal={terminal} onTerminal={() => setTerminal(!terminal)} />
            <ModelPicker key={chat.selectedId ?? "draft"} data={data} threadId={chat.selectedId} thread={selected || undefined} open={picker} onOpenChange={setPicker} onSelection={setSelection} /></>}
          trailing={<>
            {onRecord && <button type="button" className="composer-record" aria-label={t("composerRecord")} title={t("composerRecord")} onClick={onRecord}><Icon name="mic" /></button>}
            {data.talk && <TalkButton talk={talk} disabled={chat.busy} />}
          </>}
          stop={chat.busy && chat.stop ? () => { void chat.stop!(); } : undefined} />
        {chat.busy && data.sendFollowUp && <small className="queue-shortcuts">{t("queueShortcuts")}</small>}
        {chat.followUpError && <p role="alert" className="chat-send-error">{t(chat.followUpError === "ended" ? "steerEnded" : "queueSendError")}</p>}
        {!talk.error && chat.pending?.failed && !(queued && queueFailed) && <p className="chat-send-error" role="alert">{t(chat.pending.creationFailed ? "chatCreateError" : "chatSendError")}</p>}
      </div>}
      {terminal && <Suspense fallback={null}><TerminalPanel key={terminalContext} owner={owner} data={data} threadId={terminalId} onPreview={openPreview} onClose={() => setTerminal(false)}
        folder={waitingForWorktree ? null : chat.detail?.worktreePath ?? project?.workspaceRoot ?? null} /></Suspense>}
    </section>
    {diffPanel && diffPanel.thread === chat.selectedId && chat.detail?.id === diffPanel.thread &&
      <CheckpointPanel key={diffPanel.thread + (diffPanel.run ?? "") + (restore?.revision ?? 0)} data={data} thread={chat.detail} initialRun={diffPanel.run} onClose={() => setDiffPanel(null)} />}
    {preview?.context === terminalContext && !mdFile && !diffPanel && <Suspense fallback={null}><PreviewPanel key={JSON.stringify(preview)} initial={preview.url} data={data} onClose={() => setPreview(null)} /></Suspense>}
    {mdFile && chat.selectedId && <Suspense fallback={null}><MarkdownPanel key={mdFile} data={data} path={mdFile} threadId={chat.selectedId} onClose={() => setMdFile(null)} onOpenFile={setMdFile} /></Suspense>}
  </>);
}

const MessageRow = memo(function MessageRow({ checkpoint, updateQueued, message, threadId, showTime, work, data, onOpenFile, openThread, briefingThread, onAskAbout }: {
  checkpoint?: ReactNode;
  updateQueued: ChatState["updateQueued"];
  message: ChatMessage; threadId: string; showTime: boolean; work: ChatActivity[];
  data: DesktopData;
  onOpenFile?: (path: string) => void; openThread: (id: string) => void;
  briefingThread?: boolean; onAskAbout?: (message: ChatMessage) => void;
}) {
  const { lang, t } = useLanguage();
  const pendingReply = message.id === "pending-reply";
  const fresh = pendingReply || message.id.startsWith("sending-");
  const sourceRevision = message.revision ?? message.createdAt;
  return <li data-role={message.role} data-fresh={fresh || undefined}>
    {showTime && !pendingReply && <time className="chat-time" dateTime={message.createdAt}>{dateAndTime(message.createdAt, lang)}</time>}
    {work.length > 0 && <WorkLog rows={work} running={pendingReply} onOpenThread={openThread} threadId={threadId} data={data} />}
    {pendingReply && !message.markdown ? <WorkingRow since={message.createdAt} />
      : <>
        {message.attachments?.length ? <MessageAttachments items={message.attachments}
          src={(item) => item.previewUrl ?? (item.id.startsWith("sending-") ? undefined : data.attachmentUrl?.(threadId, item.id))} /> : null}
        {(message.markdown || !message.attachments?.length) && <div className="chat-bubble" data-streaming={pendingReply || undefined}><span className="visually-hidden">{t(message.role === "user" ? "me" : "product")}</span>
          <div data-message-id={message.id} data-thread-id={threadId} data-source-revision={sourceRevision} data-message-text={message.markdown}><MarkdownContent source={message.markdown} variant="chat" data={data} onOpenFile={onOpenFile} /></div>
        </div>}
        {!briefingThread && message.delivery === "queued" && message.runId && <QueueControls key={message.runId} message={message} run={message.runId} update={updateQueued} />}
        {!briefingThread && message.delivery === "steered" && <small className="queue-controls">{t("queueSteered")}</small>}
        {!briefingThread && message.role === "user" && !message.delivery && <ArcaReaction id={arcaReaction(message.markdown)} fresh={fresh} label={t("chatReacted").replace("{reaction}", t(reactionName(arcaReaction(message.markdown))))} />}
        {pendingReply && <WorkingRow since={message.createdAt} />}
        {message.briefing && !pendingReply && <BriefingAside message={message} data={data} onAsk={briefingThread ? onAskAbout : undefined} />}
        {checkpoint}
      </>}
  </li>;
});

function QueueControls({ message, run, update }: { message: ChatMessage; run: string; update: ChatState["updateQueued"] }) {
  const { t } = useLanguage();
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  async function apply(text?: string) {
    setSaving(true);
    const ok = await update(run, text === undefined ? { type: "cancel" } : { type: "edit", text: text.trim() });
    setSaving(false);
    setFailed(!ok);
    if (ok) setDraft(null);
  }
  return <div className="queue-controls" role="group" aria-label={t("queueBadge")}>
    <span>{t("queueBadge")}</span>
    {draft === null ? <>
      <button type="button" disabled={saving} onClick={() => setDraft(message.markdown)}>{t("queuedEdit")}</button>
      <button type="button" disabled={saving} onClick={() => void apply()}>{t("cancel")}</button>
    </> : <>
      <textarea aria-label={t("queuedEdit")} value={draft} onChange={e => setDraft(e.target.value)} />
      <button type="button" disabled={saving || !draft.trim()} onClick={() => void apply(draft)}>{t("queueSave")}</button>
      <button type="button" disabled={saving} onClick={() => setDraft(null)}>{t("cancel")}</button>
    </>}
    {failed && <span role="alert">{t("queueUpdateError")}</span>}
  </div>;
}

/// Where a new chat runs: the chosen project's folder or a new worktree of it, else Scratch.
function RunsIn({ data, chat }: { data: DesktopData; chat: ChatState }) {
  const { t } = useLanguage();
  const project = chat.projects.find(({ id }) => id === chat.target.projectId);
  if (!project) return chat.projects.length ? <p className="runs-in">{t("runsIn")} <b>{t("projectScratch")}</b></p> : null;
  return <div className="runs-in-block"><div className="runs-in"><span>{t("runsIn")}</span><b title={project.workspaceRoot}>{project.title}</b>
    <span role="radiogroup" aria-label={t("runsIn")}>{(["folder", "worktree"] as const).map((w) =>
      <button key={w} type="button" role="radio" disabled={w === "worktree" && !project.canWorktree} aria-checked={chat.target.workspace === w} onClick={() => chat.setWorkspace(w)}>{t(w === "folder" ? "runInFolder" : "runInWorktree")}</button>)}</span></div>
    {chat.target.workspace === "worktree" && data.projectBranches && <BaseBranch data={data} chat={chat} projectId={project.id} />}</div>;
}

/// The branch a new worktree starts from: the checked-out one unless another local branch is picked.
function BaseBranch({ data, chat, projectId }: { data: DesktopData; chat: ChatState; projectId: string }) {
  const { t } = useLanguage();
  const [found, setFound] = useState<GitBranches | "error" | null>(null);
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const { baseRef } = chat.target;
  const setBaseRef = chat.setBaseRef;
  useEffect(() => {
    const abort = new AbortController();
    setFound(null);
    setOpen(false);
    data.projectBranches!(projectId, abort.signal).then(
      (value) => { if (!abort.signal.aborted) setFound(value); },
      () => { if (!abort.signal.aborted) setFound("error"); });
    return () => abort.abort();
  }, [data, projectId]);
  // A remembered pick that no longer exists falls back to the current branch.
  useEffect(() => {
    if (baseRef && found && found !== "error" && !found.branches.includes(baseRef)) setBaseRef(null);
  }, [baseRef, found, setBaseRef]);
  if (found === "error") return <p className="runs-in" role="alert">{t("baseBranchError")}</p>;
  if (!found) return <p className="runs-in" role="status">{t("gitLoadingBranches")}</p>;
  const shown = baseRef ?? found.current;
  const needle = filter.trim().toLowerCase();
  const names = found.branches.filter((name) => name.toLowerCase().includes(needle));
  return <div className="base-branch">
    <div className="runs-in"><span>{t("baseBranch")}</span>
      <button type="button" className="git-branch" aria-label={t("baseBranchPick")} aria-expanded={open} disabled={found.branches.length < 2}
        onClick={() => { setOpen(!open); setFilter(""); }}>{shown ?? t("gitDetached")}</button></div>
    {open && <>
      {found.branches.length > 8 && <input type="search" className="thread-search" aria-label={t("baseBranchFilter")} placeholder={t("baseBranchFilter")}
        value={filter} onChange={(event) => setFilter(event.target.value)} />}
      <ul className="git-branches" aria-label={t("gitBranchList")}>{names.length === 0 ? <li className="runs-in">{t("baseBranchNone")}</li> : names.map((name) =>
        <li key={name}><button type="button" className="changed-action" aria-current={name === shown || undefined}
          onClick={() => { setBaseRef(name === found.current ? null : name); setOpen(false); }}>{name}</button></li>)}</ul></>}
  </div>;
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
