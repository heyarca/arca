import { imeActive, useRegisterCommands } from "../data/commandPalette";
import { lazy, memo, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { AttachMenu } from "../components/AttachMenu";
import { AskChecklist } from "../components/AskChecklist";
import { ScheduleIndicator } from "../components/ScheduleIndicator";
import { SearchField } from "../components/SearchField";
import { MessageAttachments } from "../components/Attachments";
import { admit, MAX_IMAGE_BYTES, release, type ComposerAttachment } from "../data/attachments";
import { DROP_FILES_EVENT, NEW_CHAT_FILES_EVENT, noteDraft, takeNewChatFiles } from "../data/sidebarDrafts";
import { prepareImages } from "../data/imageIntake";
import { createDrafts, sendingDraft, stash } from "../data/promptDrafts";
import { HighlightBar } from "../components/HighlightBar";
import { billingOf, ModelPicker, rememberMeteredChoice } from "../components/ModelPicker";
import { ArcaReaction } from "../components/ArcaReaction";
import { useSmoothText, WorkingRow } from "../components/ChatMotion";
import { ChatChoiceCard } from "../components/ChatChoiceCard";
import { ChatConnect } from "../components/connections/ConnectionsPage";
import { readChatChoice } from "../data/chatChoice";
import { QuestionCard } from "../components/QuestionCard";
import { ChatApprovalCard } from "../components/ChatApprovalCard";
import { MessageActions } from "../components/MessageActions";
import { PlanCard, PLAN_PROMPT } from "../components/PlanCard";
import { RunBanners } from "../components/RunBanners";
import { LimitBanner, UsageMeter } from "../components/UsageMeter";
import { McpSignIn } from "../components/McpSignIn";
import { SecretCard } from "../components/SecretCard";
import { WorkLog } from "../components/WorkLog";
import { HtmlRenders } from "../components/HtmlRender";
import { UndoTurn } from "../components/UndoTurn";
import { CheckpointPanel } from "../components/CheckpointPanel";
import { ChangedFiles } from "../components/ChangedFiles";
import { brainLabel, buildHighlightRequestFor } from "../data/brain";
import type { HighlightAction, HighlightSelection } from "../data/brain";
import { arcaReaction, reactionName } from "../data/reaction";
import { CharacterPopover } from "../components/CharacterSheet";
import { useCharacterName } from "../design/characterPrefs";
import { Composer } from "../components/Composer";
import { AgentSessions } from "../components/AgentSessions";
import { MemoryImportOffer } from "../components/MemoryImport";
import { FirstRunConnect, QueuedCard, subscriptionSelection, useAiStatus, useQueuedMessage } from "../components/FirstRunConnect";
import type { QueuedMessage } from "../components/FirstRunConnect";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import { ThreadList } from "../components/ThreadList";
import type { ReactNode } from "react";
import type { ChatActivity, ChatMessage, ChatSelection, DesktopData, GitBranches } from "../data/contract";
import { useChat } from "../data/useChat";
import { queueSeparateTask } from "../data/followUp";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import { BriefingAside } from "../components/BriefingMessage";
import { OverlapBanner, ReplyWork, type MainChat } from "../components/Captain";
import { readSplit, refreshThreadMap, useThreadMap } from "../data/captain";
import { reasonLine } from "../data/briefings";
import { mainThreadId } from "../data/sidebarPrefs";
import { isMainThread } from "../data/threadSections";
import "../styles/swift-chat.css";
import "../styles/chat-motion.css";
import "../styles/briefing.css";

const PreviewPanel = lazy(() => import("../components/PreviewPanel").then(m => ({ default: m.PreviewPanel })));
const TerminalPanel = lazy(() => import("../components/TerminalPanel").then(m => ({ default: m.TerminalPanel })));
const FilePanel = lazy(() => import("../components/FilePanel").then(m => ({ default: m.FilePanel })));
const FileBrowser = lazy(() => import("../components/FileBrowser").then(m => ({ default: m.FileBrowser })));
const PullRequestPanel = lazy(() => import("../components/PullRequestPanel").then(m => ({ default: m.PullRequestPanel })));
const NO_WORK: ChatActivity[] = [];
const NO_MESSAGES: ChatMessage[] = [];
const NO_FILES: ComposerAttachment[] = [];

function greeting(hour: number) {
  return hour >= 5 && hour < 11 ? "goodMorning" : hour < 17 && hour >= 11 ? "goodAfternoon"
    : hour >= 17 && hour < 22 ? "goodEvening" : "goodNight";
}

type ThreadView = { id: string; title: string; main: boolean; messages: ChatMessage[] };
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

export function ChatCanvas({ data, chat, onOpenMain, draft, onDraftUsed, onAskAbout, onAgentSkills, onCalendarDraft, welcomeExtra, owner = "local", onOpenNote }: {
  data: DesktopData; chat: ChatState;
  /** The way back from any other chat to the main one. */
  onOpenMain?: () => void;
  /** `/agent-skills`: opens Settings on Agent Skills for this chat's project. */
  onAgentSkills?: (projectId: string | undefined) => void;
  /** `/calendar`: opens the reviewed event draft; never sends a chat message. */
  onCalendarDraft?: () => void;
  draft?: string;
  onDraftUsed?: () => void;
  /** Opens a normal new chat with the composer pre-filled (the briefing "Ask about this" draft). */
  onAskAbout?: (text: string) => void;
  /** Opens Memory on one My Notes note (the "Save" action on a finished reply). */
  onOpenNote?: (noteId: string) => void;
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
  const [seed, setSeed] = useState<{ key: number; scope: number; text: string } | null>(null);
  const [sessionsScope, setSessionsScope] = useState<number | null>(null);
  const [folderFailed, setFolderFailed] = useState(false);
  const [replied, setReplied] = useState(readReplied);
  const threadRef = useRef<HTMLElement>(null);
  const pinned = useRef(true);
  const [picker, setPicker] = useState(false);
  const [picked, setPicked] = useState<{ threadId: string | null; selection: ChatSelection | undefined }>();
  const selection = picked?.threadId === chat.selectedId ? picked.selection : undefined;
  const setSelection = useCallback((selection: ChatSelection | undefined) => {
    setPicked({ threadId: chat.selectedId, selection });
  }, [chat.selectedId]);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
  const selected = chat.selectedId && Array.isArray(chat.threads) ? chat.threads.find(({ id }) => id === chat.selectedId) : undefined;
  const draftScope = JSON.stringify([owner, ...(chat.selectedId ? ["thread", chat.selectedId] : ["new", chat.target.projectId, chat.target.workspace])]);
  // Restore the thread's mode as soon as its message preview is visible. An explicit
  // composer choice applies to this conversation only (a new chat: its project, whichever
  // folder or worktree it runs in) and survives a late detail response.
  const planScope = JSON.stringify([owner, ...(chat.selectedId ? ["thread", chat.selectedId] : ["new", chat.target.projectId])]);
  const [planChoice, setPlanChoice] = useState<{ scope: string; enabled: boolean } | null>(null);
  const recordedMode = (chat.detail?.id === chat.selectedId ? chat.detail : selected)?.interactionMode;
  const planMode = planChoice?.scope === planScope ? planChoice.enabled : recordedMode === "plan";
  const togglePlanMode = () => setPlanChoice({ scope: planScope, enabled: !planMode });
  useEffect(() => { setPlanChoice(choice => choice?.scope === planScope ? choice : null); }, [planScope]);
  // `/clear`: the next message starts a fresh agent session without the earlier conversation.
  const [freshNext, setFreshNext] = useState(false);
  const turnSelection = (): ChatSelection => ({ ...selection, interactionMode: planMode ? "plan" : "default", ...(freshNext ? { freshContext: true } : {}) });
  const [terminal, setTerminal] = useState(false);
  // Files waiting for the next message: picked, pasted (⌘V) or dropped anywhere on the chat. Each
  // owner and thread (a new chat: its project and workspace) keeps its own, so a switch never
  // carries files into another conversation.
  const [draftStore] = useState(createDrafts);
  useEffect(() => {
    window.addEventListener("pagehide", draftStore.flush);
    return () => { window.removeEventListener("pagehide", draftStore.flush); draftStore.flush(); };
  }, [draftStore]);
  const [stashed, setStashed] = useState(stash.list);
  /** Puts text in the composer and saves it as this scope's draft, so a switch away and back keeps it. */
  const seedDraft = useCallback((text: string) => {
    draftStore.set(draftScope, text);
    noteDraft(chat.selectedId, text);
    setSeed(seed => ({ key: (seed?.key ?? 0) + 1, scope: chat.viewGeneration, text }));
  }, [draftStore, draftScope, chat.selectedId, chat.viewGeneration]);
  /** Adds text under the current draft (diff comments, terminal output) and puts it in the composer. */
  const appendDraft = useCallback((text: string) => {
    const current = draftStore.get(draftScope)?.trimEnd();
    seedDraft(current ? current + "\n\n" + text : text);
  }, [draftStore, draftScope, seedDraft]);
  // A draft handed over from another screen (a meeting's "Arca it", a briefing's "Ask about this") goes under
  // what is already typed here, once.
  useEffect(() => {
    if (!draft) return;
    const typed = draftStore.get(draftScope);
    seedDraft(!typed.trim() ? draft : typed.endsWith(draft) ? typed : typed.trimEnd() + "\n\n" + draft);
    onDraftUsed?.();
  }, [draft, onDraftUsed, draftStore, draftScope, seedDraft]);
  const [drafts, setDrafts] = useState<Record<string, ComposerAttachment[]>>({});
  const reservedFiles = useRef(new Set<string>());
  const attachments = drafts[draftScope]?.filter(file => !reservedFiles.current.has(file.key)) ?? NO_FILES;
  const attachmentsRef = useRef(attachments);
  attachmentsRef.current = attachments;
  const [dropping, setDropping] = useState(false);
  // The reserved Briefings conversation is read-only: no sends, no project or thread mutations.
  const briefing = chat.detail?.briefing === true;
  const canAttach = Boolean(data.attachmentUrl) && !briefing;
  const attach = useCallback((files: File[], pasted = false) => {
    // iPhone photos and oversized images are converted first; the rest goes straight through.
    const convert = !pasted && files.some(file => /^image\/(heic|heif)$/i.test(file.type) || /\.(heic|heif)$/i.test(file.name) || (file.type.startsWith("image/") && file.size > MAX_IMAGE_BYTES));
    const take = (ready: File[]) => {
      const { added, refusal } = admit(attachmentsRef.current, ready, pasted);
      if (added.length) setDrafts((current) => ({ ...current, [draftScope]: [...(current[draftScope] ?? []), ...added] }));
      if (refusal) setNotice({ ok: false, text: t(refusal.reason).replace("{name}", refusal.name) });
    };
    if (convert) void prepareImages(files).then(take); else take(files);
  }, [t, draftScope]);
  // Files dropped on a sidebar row land in that thread's composer once it is the open one.
  useEffect(() => {
    if (!canAttach || !chat.selectedId) return;
    const onDrop = (event: Event) => {
      const { threadId, files } = (event as CustomEvent<{ threadId: string; files: File[] }>).detail;
      if (threadId === chat.selectedId && files.length) attach(files);
    };
    window.addEventListener(DROP_FILES_EVENT, onDrop);
    return () => window.removeEventListener(DROP_FILES_EVENT, onDrop);
  }, [canAttach, chat.selectedId, attach]);
  // Files dropped on the notch wait for the new-chat composer.
  useEffect(() => {
    if (!canAttach || chat.selectedId) return;
    const take = () => { const files = takeNewChatFiles(); if (files.length) attach(files); };
    take();
    window.addEventListener(NEW_CHAT_FILES_EVENT, take);
    return () => window.removeEventListener(NEW_CHAT_FILES_EVENT, take);
  }, [canAttach, chat.selectedId, attach]);
  // Arca wrote first: its message shows here at once. What is being typed stays, and goes to the same chat when it is sent.
  const { startedMain, openThread: openStarted } = chat;
  const composing = attachments.length > 0 || queued !== null;
  // It wrote on the model picked here, so that pick is the new chat's too.
  useEffect(() => { if (startedMain) rememberMeteredChoice(startedMain, selection, owner); }, [startedMain, selection, owner]);
  useEffect(() => {
    if (startedMain && !composing && !draftStore.get(draftScope).trim()) void openStarted(startedMain);
  }, [startedMain, openStarted, composing, draftStore, draftScope]);
  const removeAttachment = useCallback((key: string) => setDrafts((current) => {
    const list = current[draftScope] ?? [];
    release(list.filter((item) => item.key === key));
    return { ...current, [draftScope]: list.filter((item) => item.key !== key) };
  }), [draftScope]);
  /** Drops sent files from whichever draft they were in (a new chat becomes a thread on send). */
  const dropSent = useCallback((sent: Set<string>) => setDrafts((current) =>
    Object.fromEntries(Object.entries(current).map(([scope, list]) => [scope, list.filter((item) => !sent.has(item.key))]))), []);
  // One message id per draft from its first submit, so a retry of the same draft never posts twice.
  const failedDrafts = useRef(new Map<string, string>());
  const [mdFile, setMdFile] = useState<string | null>(null);
  // The folder's file browser (T3 file pane): tree, ⌘P find by name, ⇧⌘F search contents.
  const [files, setFiles] = useState<import("../components/FileBrowser").FileMode | null>(null);
  const [prPanel, setPrPanel] = useState<string | null>(null);
  const [diffPanel, setDiffPanel] = useState<{ thread: string; run: string | null } | null>(null);
  const [restore, setRestore] = useState<
    | { type: "pending" | "paused"; thread: string; run: string; request: string; revision: number; kept: boolean; prompt?: string }
    | { type: "notice"; thread: string; key: "undoFailed" | "undoPartial" | "undoDone" | "undoKeepDone" | "undoRefreshError"; revision: number }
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
        let key: "undoFailed" | "undoPartial" | "undoDone" | "undoKeepDone" | "undoRefreshError" = "undoFailed";
        if (status === "restored" || status === "partial") {
          key = restore.kept ? "undoKeepDone" : status === "restored" ? "undoDone" : "undoPartial";
          if (restore.prompt) seedDraft([restore.prompt, draftStore.get(draftScope)].filter(Boolean).join("\n"));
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
  }, [restore, data.revertStatus, chat.selectedId, refresh, viewGeneration, seedDraft, draftStore, draftScope]);
  function showDiff(id: string, run: string | null) { setMdFile(null); setPreview(null); setDiffPanel({ thread: id, run }); }
  const showMarkdown = useCallback((path: string) => { setDiffPanel(null); setMdFile(path); }, []);
  useEffect(() => { setMdFile(null); setPreview(null); setDiffPanel(null); setRestore(null); setFreshNext(false); setFiles(null); setPrPanel(null); }, [owner, chat.selectedId, chat.target.projectId]);
  // ⌘J toggles the terminal (T3); never in the read-only Briefings thread.
  useEffect(() => {
    if (briefing) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "j") { event.preventDefault(); setTerminal((open) => !open); }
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
  const stored = chat.saved?.messages ?? (Array.isArray(chat.messages) ? chat.messages : NO_MESSAGES);
  const storedIds = useMemo(() => new Set(stored.map(message => message.id)), [stored]);
  // What each turn was asked, kept past a rewind that hides the turn, so Undo can put the prompt back.
  const promptsByRun = useRef(new Map<string, string>());
  useEffect(() => { for (const m of stored) if (m.role === "user" && m.runId) promptsByRun.current.set(m.runId, m.markdown); }, [stored]);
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
  const openPreview = (url: string) => { setMdFile(null); setDiffPanel(null); setFiles(null); setPrPanel(null); setPreview({ context: terminalContext, url }); };
  // Files are read from the thread's folder, or the chosen project's before the first message.
  const fileScope = briefing || !data.listFiles ? null : chat.selectedId ?? (projectId ? `project:${projectId}` : null);
  const openFiles = (mode: "tree" | "find" | "grep") => { if (!fileScope) return; setMdFile(null); setDiffPanel(null); setPreview(null); setPrPanel(null); setFiles(mode); };
  const openFilesRef = useRef(openFiles);
  openFilesRef.current = openFiles;
  // ⌘P finds a file by name, ⇧⌘F searches file contents (T3); the palette and an IME keep their keys.
  useEffect(() => {
    if (!fileScope) return;
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || event.altKey || event.repeat || imeActive(event)) return;
      const key = event.key.toLowerCase();
      if ((key !== "p" || event.shiftKey) && (key !== "f" || !event.shiftKey)) return;
      if (document.querySelector("[data-testid=\"command-palette\"]")) return;
      event.preventDefault();
      openFilesRef.current(key === "p" ? "find" : "grep");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [fileScope]);
  const streaming = Boolean(chat.pending && !chat.pending.failed);
  const replies = streaming ? chat.pending?.replies : undefined;
  const lastReply = replies?.at(-1);
  const smooth = useSmoothText(lastReply?.markdown ?? chat.pending?.markdown ?? "", lastReply?.id);
  const workingSince = streaming && (!chat.following || lastReply) ? chat.pending?.createdAt : undefined;
  const pendingId = workingSince ? lastReply?.id ?? "pending-reply" : undefined;
  let live = [...stored, ...chat.outgoing.filter(message => !storedIds.has(message.id))];
  if (replies?.length) {
    // A refresh can already include a reply still arriving over SSE. Keep its position and key.
    const merged = new Map(live.map(message => [message.id, message]));
    for (const reply of replies) {
      merged.set(reply.id, reply === lastReply && reply.markdown !== smooth ? { ...reply, markdown: smooth } : reply);
    }
    live = [...merged.values()];
  } else if (pendingId && workingSince) {
    live = [...live, { id: pendingId, role: "assistant", markdown: smooth, createdAt: workingSince }];
  }
  // The main chat hands work to other threads and shows it under the reply that did.
  const isMain = Boolean(selected && isMainThread(selected)) || Boolean(chat.detail && chat.detail.id === chat.selectedId && isMainThread(chat.detail));
  const threadMap = useThreadMap(data, !briefing);
  const [autoWorktree, setAutoWorktree] = useState<string | null>(null);
  useEffect(() => { if (chat.detail?.autoWorktree && chat.detail.id) setAutoWorktree(chat.detail.id); }, [chat.detail]);
  const loadedThread = useRef<ChatState["detail"]>(null);
  if (chat.detail?.id === chat.selectedId) loadedThread.current = chat.detail;
  const transcriptReady = Boolean(chat.selectedId && chat.detail?.id === chat.selectedId);
  // Only an authoritative thread read can settle a send interrupted by a restart.
  // Neither cached history nor optimistic bubbles count as delivery.
  const recovering = useRef<number | null>(null);
  useEffect(() => {
    if (!transcriptReady || streaming || !chat.detail || chat.detail.sendPending || recovering.current === chat.viewGeneration) return;
    recovering.current = chat.viewGeneration;
    let typed = draftStore.get(draftScope);
    // Only the first main message can be protected before it has a thread ID.
    // Retry the move if storage filled up during thread creation.
    if (isMain) {
      const first = JSON.stringify([owner, "new", null, "folder"]);
      for (const row of sendingDraft.list(first)) {
        if (sendingDraft.begin(draftScope, row)) sendingDraft.finish(first, row.id);
      }
    }
    const rows = sendingDraft.list(draftScope);
    if (!rows.length) return;
    const saved = new Set(chat.detail.messages.map(message => message.id));
    const missing = rows.filter(row => !saved.has(row.id));
    for (const row of rows) {
      if (typed === row.text) typed = "";
      if (saved.has(row.id)) sendingDraft.finish(draftScope, row.id);
    }
    const retry = missing[0];
    if (retry && missing.length === 1 && !typed) {
      failedDrafts.current.set(JSON.stringify([draftScope, retry.text, []]), retry.id);
      seedDraft(retry.text);
    } else {
      seedDraft([...missing.map(row => row.text), typed].filter(Boolean).join("\n"));
      draftStore.flush();
      for (const row of missing) sendingDraft.finish(draftScope, row.id);
    }
  }, [transcriptReady, streaming, chat.detail, chat.viewGeneration, draftScope, draftStore, seedDraft, isMain, owner]);
  const renderedThread = chat.saved ?? loadedThread.current;
  const thread: ThreadView | undefined = chat.selectedId && (live.length > 0 || chat.saved) && renderedThread
    ? { id: renderedThread.id, title: renderedThread.title || t("newChat"), main: isMainThread(renderedThread), messages: live }
    : undefined;
  // Arca writes first on the model picked here, so a pick counts before the next message goes out on it. A lost
  // one is told again with that message. One goes out after the other: the last pick is the one that stays.
  const { pickMainModel } = data;
  const picksMain = isMain || chat.startingMain;
  const lastPick = useRef<Promise<void>>(Promise.resolve());
  const onPicked = useMemo(() => picksMain && pickMainModel ? (pick: Parameters<typeof pickMainModel>[0]) => {
    lastPick.current = lastPick.current.then(() => pickMainModel(pick)).catch(() => undefined);
  } : undefined, [picksMain, pickMainModel]);
  const mood = streaming ? "thinking" : "idle";
  const { name: characterName } = useCharacterName();
  // This window had a main chat before and the list is not read yet, so the welcome of a first start would be wrong.
  const returning = chat.threads === null && mainThreadId() !== null;
  // The same while the messages are still loading, so a slow start does not look like an empty chat.
  const header = (title: string, main: boolean) => <header className="chat-canvas-header">
    {main ? <CharacterButton size="avatar" mood={mood} />
      : onOpenMain && <button type="button" className="icon-button subtle" aria-label={t("back")} title={t("back") + " (⌘1)"} onClick={onOpenMain}><Icon name="back" /></button>}
    <h2 title={main ? undefined : title}>{main ? characterName || t("product") : title}</h2>
    <ScheduleIndicator at={chat.detail?.nextScheduledAt ?? selected?.nextScheduledAt} />
    {fileScope && project && <button type="button" className="icon-button subtle chat-files" aria-label={t("fileBrowser")} title={t("fileBrowser") + " (⌘P)"}
      aria-pressed={files !== null} onClick={() => files ? setFiles(null) : openFiles("tree")}><Icon name="folder" /></button>}
  </header>;
  // Work rows by run, shown above the reply of that run; the turn in flight shows its own rows.
  const byRun = useMemo(() => {
    const groups = new Map<string, ChatActivity[]>();
    if (chat.saved) return groups;
    for (const row of chat.activity) {
      if (!row.runId) continue;
      const group = groups.get(row.runId);
      if (group) group.push(row);
      else groups.set(row.runId, [row]);
    }
    return groups;
  }, [chat.activity, chat.saved]);
  // A reply that handed work off or proposes a split shows its card with it, not with the next poll.
  const replyCount = stored.filter(message => message.role === "assistant").length;
  useEffect(() => { if (isMain && replyCount) refreshThreadMap(data); }, [data, isMain, replyCount]);
  // Stay pinned to the bottom only while the reader is there.
  const onScroll = () => { const el = threadRef.current; if (el) pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48; };
  const cards = isMain ? threadMap?.captain?.reduce((n, run) => n + (run.replyId ? run.tasks.length : 1), 0) ?? 0 : 0;
  const { chrome, room } = useRoom();
  useLayoutEffect(() => {
    const el = threadRef.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [live.length, replies, smooth, chat.pending?.activity.length, chat.detail?.pendingQuestions?.length, chat.selectedId, cards, room]);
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
  const waitingForRoute = ai.ready !== true || (ai.providers.length > 0 && !chipSelection && !selection?.allowMetered);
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
          rememberMeteredChoice(threadId, chosen, owner);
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
    seedDraft(queued.text);
    setQueued(null);
    setFailedQueueId(null);
  }
  function submitDraft(text: string, queue = false, files = attachmentsRef.current, resumeKey?: string) {
    if (resumeKey && (chat.busy || waitingForRoute || !transcriptReady || chat.detail?.id !== chat.selectedId || chat.detail?.messages.at(-1)?.connectKey !== resumeKey)) return Promise.resolve(false);
    pinned.current = true;
    if (waitingForRoute && !chat.busy) {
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
    let followUp: "queue" | "steer" | undefined;
    if (chat.busy && data.sendFollowUp) {
      const active = chat.detail?.activeRunId;
      const prompt = active ? stored.find(message => message.role === "user" && message.runId === active) : undefined;
      const started = chat.detail?.activeRunStartedAt ?? prompt?.createdAt ?? chat.pending?.createdAt;
      followUp = queue || queueSeparateTask(text, prompt?.markdown ?? "", started) ? "queue" : "steer";
    }
    const key = JSON.stringify([draftScope, text, files.map(item => item.key)]);
    const messageId = resumeKey ?? failedDrafts.current.get(key) ?? crypto.randomUUID();
    const protect = picksMain && !resumeKey && !files.length;
    let scope = draftScope;
    if (protect) sendingDraft.begin(scope, { id: messageId, text });
    failedDrafts.current.delete(key);
    const sent = new Set(files.map(item => item.key));
    for (const id of sent) reservedFiles.current.add(id);
    return new Promise<boolean>(resolve => {
      const releaseFiles = () => { for (const id of sent) reservedFiles.current.delete(id); };
      let accepted = false;
      const chosen = turnSelection();
      void chat.send(text, chosen, undefined, { followUp, attachments: files, messageId,
        onCreated: threadId => {
          rememberMeteredChoice(threadId, chosen, owner);
          const next = JSON.stringify([owner, "thread", threadId]);
          if (protect && sendingDraft.begin(next, { id: messageId, text })) {
            sendingDraft.finish(scope, messageId);
            scope = next;
          }
        },
        onAccepted: () => {
          if (protect) sendingDraft.finish(scope, messageId);
          accepted = true;
          if (freshNext && !followUp) setFreshNext(false);
          releaseFiles();
          dropSent(sent);
          resolve(true);
        } }).then(() => {
        if (accepted) return;
        if (resumeKey) {
          const question = chat.detail?.messages.findLast(message => message.role === "user")?.markdown;
          if (question && draftStore.get(draftScope) !== question) appendDraft(question);
        } else {
          failedDrafts.current.set(key, messageId);
        }
        releaseFiles();
        if (sent.size) setDrafts(current => ({ ...current }));
        resolve(false);
      });
    });
  }
  const respondRef = useRef((text: string, key?: string) => submitDraft(text, false, NO_FILES, key));
  respondRef.current = (text, key) => transcriptReady ? submitDraft(text, false, NO_FILES, key) : Promise.resolve(false);
  const respondToChoice = useCallback((text: string, key?: string) => respondRef.current(text, key), []);
  const openThread = chat.openThread;
  // "Ask about this": quote the stored brief under a divider; the question typed above it
  // is the user's own, sent from an ordinary thread. Nothing runs on its own.
  // The row is memoized; keep this handler stable across parent renders so streaming does not
// re-render every message (the latest callback still arrives through the ref).
const askAboutRef = useRef(onAskAbout);
askAboutRef.current = onAskAbout;
const askAboutMessage = useCallback((message: ChatMessage) =>
    askAboutRef.current?.(`\n---\n${message.markdown.split("\n").map((line) => `> ${line}`).join("\n")}`), []);
  // Stable across renders so memoized rows stay put while a reply streams.
  const forkRef = useRef<(run: string) => Promise<void>>(async () => {});
  forkRef.current = async (run: string) => {
    const id = chat.selectedId;
    if (!id || !data.forkChatThread) return;
    try {
      const forked = await data.forkChatThread(id, run);
      void chat.loadThreads();
      await chat.openThread(forked.id);
    } catch { setNotice({ ok: false, text: t("forkFailed") }); }
  };
  const forkFrom = useCallback((run: string) => forkRef.current(run), []);
  // What this chat was asked, oldest first, for ↑ recall. Messages of other senders and plan runs are skipped.
  const promptHistory = useMemo(() => stored.flatMap(m => m.role === "user" && !m.briefing && !m.sender && !m.handedOff && m.markdown.trim() && !m.markdown.startsWith(PLAN_PROMPT) ? [m.markdown] : [])
    .filter((text, i, all) => text !== all[i - 1]), [stored]);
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
    ...(fileScope ? [{ id: "files-find", label: t("cpGoToFile"), shortcut: "⌘P", run: () => openFiles("find") },
      { id: "files-grep", label: t("cpSearchFiles"), shortcut: "⇧⌘F", run: () => openFiles("grep") },
      { id: "files-tree", label: t("fileBrowser"), run: () => openFiles("tree") }] : []),
    ...(thread && data.threadDiff ? [{ id: "diff", label: t("viewDiff"), shortcut: "⌘D", run: () => press("diff"),
      enabled: () => Boolean(threadRef.current?.querySelector<HTMLButtonElement>("[data-command=\"diff\"]:not(:disabled)")) }] : []),
  ]);
  // ⌘D toggles the diff panel (T3's diff.toggle) by pressing the changed-files button; the terminal keeps its own keys, the palette and an IME keep theirs.
  useEffect(() => {
    if (briefing) return;
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || event.shiftKey || event.altKey || event.repeat || event.key.toLowerCase() !== "d") return;
      if (imeActive(event) || document.querySelector("[data-testid=\"command-palette\"]") || (event.target as Element | null)?.closest?.(".terminal-panel")) return;
      const button = threadRef.current?.querySelector<HTMLButtonElement>("[data-command=\"diff\"]");
      if (!button || button.disabled) return;
      event.preventDefault();
      button.click();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [briefing]);
  // Stable while a reply streams, so the memoized rows stay put.
  const { selectedId: mainId, projects: allProjects, loadThreads } = chat;
  const mainProject = chat.detail?.projectId ?? null;
  const mainChat = useMemo<MainChat | undefined>(() => mainId ? {
    mainId, mainProject, projects: allProjects, onStarted: () => { void loadThreads(); },
  } : undefined, [mainId, mainProject, allProjects, loadThreads]);
  const composerMenu = {
    data,
    scope: { threadId: chat.selectedId, projectId: chat.selectedId ? undefined : chat.target.projectId, provider: chat.selectedId ? chat.detail?.provider : selection?.provider },
    builtins: {
      new: chat.selectedId ? chat.newChat : undefined,
      clear: chat.selectedId ? () => { setFreshNext(true); setNotice({ ok: true, text: t("clearArmed") }); } : undefined,
      model: () => setPicker(true),
      "usage-limits": () => {
        const provider = ai.providers.find(p => p.id === (chat.selectedId ? chat.detail?.provider : selection?.provider));
        const windows = (provider?.usageWindows ?? []).filter(w => !w.resetsAt || Date.parse(w.resetsAt) > Date.now());
        setNotice({ ok: true, text: windows.length ? windows.map(w => t("usageLine").replace("{label}", w.label).replace("{percent}", String(Math.round(w.usedPercent)))).join(" · ") : t("usageNone") });
      },
      "clear-queue": chat.selectedId && queuedRuns.length ? () => { for (const run of queuedRuns) void chat.updateQueued(run, { type: "cancel" }); } : undefined,
      terminal: () => setTerminal((was) => !was),
      diff: thread && data.threadDiff ? () => press("diff") : undefined,
      commit: thread && data.runGit ? () => press("commit") : undefined,
      // The panel checks the id against the project list itself, which may still be loading here.
      "agent-skills": onAgentSkills && data.agentSkillLinks ? () => onAgentSkills(projectId ?? undefined) : undefined,
      "agent-sessions": data.agentSessions && !briefing ? () => setSessionsScope(chat.viewGeneration) : undefined,
      calendar: onCalendarDraft,
    },
  };
  return (<>
    <section className="chat-canvas" aria-label={t("chat")} data-detail={Boolean(thread)} data-dropping={dropping || undefined}
      onDragOver={canAttach ? (event) => { if (!event.dataTransfer.types.includes("Files")) return; event.preventDefault(); event.dataTransfer.dropEffect = "copy"; setDropping(true); } : undefined}
      onDragLeave={canAttach ? (event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropping(false); } : undefined}
      onDrop={canAttach ? (event) => { if (!event.dataTransfer.types.includes("Files")) return; event.preventDefault(); setDropping(false); attach([...event.dataTransfer.files]); } : undefined}>
      {dropping && <div className="chat-drop" aria-hidden="true"><span>{t("attachDrop")}</span></div>}
      {chat.messages === "error" ? <div className="chat-welcome" role="alert"><p>{t("loadError")}</p><button className="button" type="button" onClick={() => { if (chat.selectedId) void chat.openThread(chat.selectedId); }}>{t("tryAgain")}</button></div>
        : thread ? <article ref={threadRef} onScroll={onScroll} className="swift-chat-thread" aria-busy={streaming} data-thread-id={thread.id}>
          {header(thread.title, thread.main)}
          <ol className="thread-messages" inert={(!transcriptReady && !chat.saved) || undefined}>{thread.messages.map((message, i) => {
            const previous = thread.messages[i - 1];
            const showTime = !previous || new Date(message.createdAt).getTime() - new Date(previous.createdAt).getTime() >= 30 * 60 * 1000
              || new Date(message.createdAt).toDateString() !== new Date(previous.createdAt).toDateString();
            const pendingReply = message.id === pendingId;
            const runId = message.runId;
            const lastOfRun = runId && runId !== lastReply?.runId && lastReplies.get(runId) === message.id;
            const work = pendingReply ? chat.pending?.activity ?? NO_WORK : message.role === "assistant" && runId && lastOfRun ? byRun.get(runId) ?? NO_WORK : NO_WORK;
            const order = chat.detail?.id === thread.id ? chat.detail.queuedRuns : undefined;
            return <MessageRow updateQueued={chat.updateQueued} key={message.id} message={message} threadId={thread.id} showTime={showTime}
              queue={message.delivery === "queued" ? order : undefined} canSteerNow={message.delivery === "queued" && Boolean(chat.detail?.activeRunId)}
              onFork={data.forkChatThread ? forkFrom : undefined} forkRun={message.role === "assistant" && runId && lastOfRun && !briefing ? runId : undefined}
              onOpenNote={message.role === "assistant" ? onOpenNote : undefined}
              checkpoint={lastOfRun && runId && threadFolder && chat.detail?.checkpointTurns?.some(c => c.runId === runId) ? <div className="checkpoint-actions">
                <button className="changed-action" onClick={() => showDiff(thread.id, runId)}>{t("viewDiff")}</button>
                {data.previewRevert && data.revertTurn && data.revertStatus && <UndoTurn data={data} thread={thread.id} run={runId}
                  busy={chat.busy || (restore?.thread === thread.id && restore.type !== "notice")} isolated={Boolean(chat.detail.worktreePath)}
                  onStarted={(request, kept) => {
                    if (chat.isCurrentView(chat.viewGeneration)) setRestore(previous => ({
                      type: "pending", thread: thread.id, run: runId, request, kept, prompt: promptsByRun.current.get(runId), revision: previous?.revision ?? 0,
                    }));
                  }} />}
              </div> : undefined}
              work={work} workingSince={pendingReply ? workingSince : undefined} data={data}
              onOpenFile={transcriptReady && data.readMarkdownFile ? showMarkdown : undefined} openThread={openThread}
              briefingThread={briefing} onAskAbout={askAboutMessage} onChoose={respondToChoice} choiceDisabled={!transcriptReady}
              savedOnly={Boolean(chat.saved)}
              main={isMain ? mainChat : undefined} latest={message.id === thread.messages.at(-1)?.id} />;
          })}</ol>
          {chat.running && !workingSince && (!chat.pending || chat.following) && <WorkingRow since={chat.detail?.updatedAt ?? ""} />}
          {!briefing && data.answerQuestion && chat.detail?.id === thread.id && chat.detail.pendingQuestions?.map(q =>
            <QuestionCard key={q.requestId} request={q} onAnswer={answers => data.answerQuestion!(thread.id, q.requestId, answers)}
              onDismiss={data.dismissQuestion ? async () => { await data.dismissQuestion!(thread.id, q.requestId); void chat.refresh(thread.id).catch(() => {}); } : undefined} />)}
          {!briefing && chat.detail?.id === thread.id && chat.detail.plan && !chat.busy && <PlanCard key={chat.detail.plan.id} plan={chat.detail.plan} data={data}
            onRun={() => { const plan = chat.detail!.plan!; return chat.send(PLAN_PROMPT + plan.markdown, { ...selection, interactionMode: "default", sourcePlanId: plan.id }); }} />}
          {!briefing && data.mcpSignIn && chat.detail?.id === thread.id && chat.detail.mcpSignIns?.map(n => <McpSignIn key={n.server + n.noticeAt} data={data} thread={thread.id} server={n.server} />)}
          {!briefing && data.respondApproval && chat.detail?.id === thread.id && chat.detail.pendingApprovals?.map(a =>
            <ChatApprovalCard key={(a.threadId ?? "") + a.requestId} approval={a} onRespond={async decision => {
              await data.respondApproval!(thread.id, a.requestId, decision, a.threadId);
              void chat.refresh(thread.id).catch(() => {});
            }} />)}
          {!briefing && data.answerSecret && chat.detail?.id === thread.id && chat.detail.pendingSecrets?.map(card =>
            <SecretCard key={card.id} request={card} onOpenLink={url => data.openMarkdownLink(url)}
              onAnswer={async answer => { await data.answerSecret!(thread.id, card.id, answer); void chat.refresh(thread.id); }} />)}
          {!briefing && chat.detail && chat.detail.id === thread.id && <ChangedFiles key={thread.id + (restore?.revision ?? 0)}
            onShowPr={data.threadPullRequest ? () => { setMdFile(null); setDiffPanel(null); setFiles(null); setPreview(null); setPrPanel(thread.id); } : undefined}
            diffOpen={diffPanel?.thread === thread.id} onViewDiff={() => diffPanel?.thread === thread.id ? setDiffPanel(null) : showDiff(thread.id, null)} data={data} thread={chat.detail} streaming={streaming} onOpenFile={data.readMarkdownFile ? showMarkdown : undefined}
            folder={threadFolder} />}
          {!briefing && !chat.saved && <HighlightBar container={threadRef} onGesture={(action, highlight) => { void onGesture(action, highlight); }}
            onQuote={quote => {
              const typed = draftStore.get(draftScope);
              const block = quote.split("\n").map(line => `> ${line}`).join("\n") + "\n\n";
              seedDraft(typed ? typed.replace(/\s*$/, "\n\n") + block : block);
            }} />}
        </article> : (chat.selectedId ? Array.isArray(chat.messages) && chat.messages.length === 0 : !returning) ? <div className="chat-welcome">
          <CharacterButton size="hero" mood={mood} />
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
          </> : <FirstRunConnect data={data} ai={ai} onConnect={(target) => setQueued(current => current
            ? { ...current, driver: target?.driver, provider: target?.provider } : current)} />}
          <MemoryImportOffer data={data} />
        </div> : <div className="chat-transcript-loading">
          {selected && header(selected.title || t("newChat"), isMain)}
          {!chat.opening && <p role="status" aria-label={t("loading")}>{t("loading")}</p>}
        </div>}
      {!briefing && <div className="chat-composer-area" ref={chrome}>
        {chat.opening === "loading" && <p className="chat-notice" role="status">{t("chatEngineStarting")}</p>}
        {chat.opening === "failed" && <p className="chat-notice chat-notice--failed" role="alert">{t("loadError")}{" "}
          <button className="text-button" type="button" onClick={() => { if (chat.selectedId) void chat.openThread(chat.selectedId); }}>{t("tryAgain")}</button></p>}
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
        {chat.selectedId && chat.detail?.id === chat.selectedId && chat.detail.limitHit && !chat.busy && <LimitBanner hit={chat.detail.limitHit} />}
        {chat.selectedId && chat.detail?.id === chat.selectedId && <RunBanners data={data} thread={chat.detail} onChanged={() => { void chat.refresh(chat.selectedId!).catch(() => {}); }} />}
        {autoWorktree && autoWorktree === chat.selectedId && <p className="overlap-note" role="status">{t("autoWorktreeNotice")}</p>}
        {chat.selectedId && chat.detail?.id === chat.selectedId && <OverlapBanner data={data} thread={chat.detail} map={threadMap}
          onMoved={() => { void chat.refresh(chat.selectedId!).catch(() => {}); void chat.loadThreads(); }} onOpen={(id) => void chat.openThread(id)} />}
        {chat.selectedId && chat.detail?.id === chat.selectedId && chat.detail.notes?.filter((n) => n.delivery === "held").slice(-3).map((n) =>
          <div key={n.id} className="chat-note" data-kind={n.kind} role="status">
            <span>{t(n.kind === "result" ? "resultFrom" : "noteFrom").replace("{title}", n.fromTitle) + t("actionsUi.separator") + t("noteHeld")}</span>
            <MarkdownContent source={n.text} variant="chat" data={data} />
          </div>)}
        {replied && !streaming && <div className="chat-phone-offer">{welcomeExtra}</div>}
        {stashed.length > 0 && <ul className="composer-stash" aria-label={t("stashList")}>{stashed.map(item => <li key={item.id}>
          <span title={item.text}>{item.text}</span>
          <button type="button" onClick={() => {
            const current = draftStore.get(draftScope);
            seedDraft(current ? current + "\n" + item.text : item.text);
            setStashed(stash.remove(item.id));
          }}>{t("stashRestore")}</button>
          <button type="button" aria-label={t("stashDelete")} onClick={() => setStashed(stash.remove(item.id))}>{t("stashDeleteShort")}</button>
        </li>)}</ul>}
        {chat.selectedId && chat.detail?.id === chat.selectedId && chat.detail.asks?.length && data.actOnAsk ? <AskChecklist key={chat.selectedId} asks={chat.detail.asks}
          act={async (askId, action) => { const id = chat.selectedId!; await data.actOnAsk!(id, askId, action); await chat.refresh(id).catch(() => {}); }} /> : null}
        <Composer key={chat.viewGeneration + ":" + (seed?.key ?? 0)} initialDraft={seed?.scope === chat.viewGeneration ? seed.text : draft || draftStore.get(draftScope) || ""}
          history={promptHistory} onStash={text => setStashed(stash.add(text))} onToggleMode={togglePlanMode}
          onDraftChange={text => {
            for (const retry of sendingDraft.list(draftScope)) {
              if (retry.text !== text && failedDrafts.current.get(JSON.stringify([draftScope, retry.text, []])) === retry.id) {
                sendingDraft.finish(draftScope, retry.id);
              }
            }
            draftStore.set(draftScope, text);
            noteDraft(chat.selectedId, text);
          }}
          onDetachedDraft={text => {
            const current = draftStore.get(draftScope);
            draftStore.set(draftScope, current ? current + "\n" + text : text);
          }} attachments={attachments} menu={composerMenu}
          onAttach={canAttach ? attach : undefined} onRemoveAttachment={removeAttachment} onSend={submitDraft} clearOnSubmit={!waitingForRoute || chat.busy} followUp={chat.busy && Boolean(data.sendFollowUp)}
          disabled={Boolean(chat.selectedId && !chat.detail) || (chat.busy && !data.sendFollowUp)}
          leading={<><AttachMenu onFiles={canAttach ? attach : undefined} plan={planMode} onPlan={togglePlanMode} terminal={terminal} onTerminal={() => setTerminal(!terminal)} />
            <ModelPicker data={data} owner={owner} threadId={chat.selectedId} thread={selected || undefined} open={picker} onOpenChange={setPicker} onSelection={setSelection} onPicked={onPicked} />
            {planMode && <button type="button" className="plan-toggle" aria-pressed="true" title={`${t("planModeHint")} (⇧Tab)`} onClick={togglePlanMode}>{t("planMode")}<Icon name="close" /></button>}</>}
          trailing={<UsageMeter provider={ai.providers.find(p => p.id === (chat.selectedId ? chat.detail?.provider : selection?.provider))} thread={chat.selectedId ? chat.detail : null} />}
          stop={chat.busy && chat.stop ? () => { void chat.stop!(); } : undefined} />
        {chat.followUpError && <p role="alert" className="chat-send-error">{t("queueSendError")}</p>}
        {chat.pending?.failed && !(queued && queueFailed) && <p className="chat-send-error" role="alert">{t(chat.pending.creationFailed ? "chatCreateError" : "chatSendError")}</p>}
      </div>}
      {terminal && <Suspense fallback={null}><TerminalPanel key={terminalContext} owner={owner} data={data} threadId={terminalId} onPreview={openPreview} onClose={() => setTerminal(false)} onSendOutput={briefing ? undefined : appendDraft}
        folder={waitingForWorktree ? null : chat.detail?.worktreePath ?? project?.workspaceRoot ?? null} /></Suspense>}
    </section>
    {diffPanel && diffPanel.thread === chat.selectedId && chat.detail?.id === diffPanel.thread &&
      <CheckpointPanel key={diffPanel.thread + (diffPanel.run ?? "") + (restore?.revision ?? 0)} data={data} thread={chat.detail} initialRun={diffPanel.run} onClose={() => setDiffPanel(null)} onComment={appendDraft}
        onOpenFile={data.readWorkspaceFile ? (path) => showMarkdown(threadFolder && !path.startsWith("/") ? `${threadFolder}/${path}` : path) : undefined} />}
    {preview?.context === terminalContext && !mdFile && !diffPanel && <Suspense fallback={null}><PreviewPanel key={preview.context} initial={preview.url} data={data} onClose={() => setPreview(null)} /></Suspense>}
    {prPanel && prPanel === chat.selectedId && !mdFile && !diffPanel && !files && <Suspense fallback={null}><PullRequestPanel key={prPanel} data={data} threadId={prPanel} onClose={() => setPrPanel(null)} /></Suspense>}
    {files && fileScope && !mdFile && !diffPanel && <Suspense fallback={null}><FileBrowser key={fileScope} data={data} scope={fileScope} mode={files} onMode={setFiles} onOpen={showMarkdown} onClose={() => setFiles(null)} /></Suspense>}
    {mdFile && (fileScope ?? chat.selectedId) && <Suspense fallback={null}><FilePanel key={mdFile} data={data} path={mdFile} threadId={(fileScope ?? chat.selectedId)!} onClose={() => setMdFile(null)} onOpenFile={setMdFile} /></Suspense>}
    {sessionsScope === chat.viewGeneration && data.agentSessions && <AgentSessions api={data.agentSessions} onClose={() => setSessionsScope(null)} onInsert={appendDraft}
      onCheckUpdates={data.system?.updates ? () => data.system!.updates.check() : undefined} />}
  </>);
}

/** The height of what stands above and with the composer. When a banner appears there or the message grows, the
 *  conversation loses that room, and the reader at its end must still see the end. */
function useRoom() {
  const [room, setRoom] = useState(0);
  const watch = useRef<ResizeObserver | null>(null);
  const chrome = useCallback((el: HTMLDivElement | null) => {
    watch.current?.disconnect();
    watch.current = null;
    if (!el || typeof ResizeObserver === "undefined") return;
    watch.current = new ResizeObserver(() => setRoom(el.offsetHeight));
    watch.current.observe(el);
  }, []);
  return { chrome, room };
}

const MessageRow = memo(function MessageRow({ checkpoint, updateQueued, message, threadId, showTime, work, workingSince, data, onOpenFile, openThread, briefingThread, onAskAbout, onChoose, choiceDisabled, savedOnly, queue, canSteerNow, onFork, forkRun, onOpenNote, main, latest }: {
  /** The last message of the chat: only it may offer to go on once an app is connected. */
  latest?: boolean;
  /** Set in the main chat: work its replies hand off or propose shows as cards, and offers stay text. */
  main?: MainChat;
  checkpoint?: ReactNode;
  queue?: string[]; canSteerNow?: boolean;
  /** Forks the conversation from a finished reply (a new thread opens). */
  onFork?: (run: string) => Promise<void>; forkRun?: string;
  /** Opens Memory on one My Notes note (the Save action's follow-up, assistant replies only). */
  onOpenNote?: (noteId: string) => void;
  updateQueued: ChatState["updateQueued"];
  message: ChatMessage; threadId: string; showTime: boolean; work: ChatActivity[]; workingSince?: string;
  data: DesktopData;
  onOpenFile?: (path: string) => void; openThread: (id: string) => void;
  briefingThread?: boolean; onAskAbout?: (message: ChatMessage) => void; onChoose: (text: string, key?: string) => Promise<boolean>; choiceDisabled: boolean; savedOnly: boolean;
}) {
  const { lang, t } = useLanguage();
  const pendingReply = Boolean(workingSince);
  const fresh = pendingReply || message.delivery === "sending";
  const sourceRevision = message.revision ?? message.createdAt;
  // A thread may end a reply with an `arca-note` (the daemon delivers it) or, in the main chat, an
  // `arca-split` proposal; neither block shows as code. In the main chat the person answers offers in
  // their own words, so a list there never turns into buttons.
  const source = useMemo(() => message.role === "assistant" && !message.calendarReply ? message.markdown.replace(/\n*```arca-note\n[\s\S]*?```\s*/g, "\n").trimEnd() : message.markdown, [message.role, message.markdown, message.calendarReply]);
  const split = useMemo(() => message.role === "assistant" && !briefingThread && !message.calendarReply ? readSplit(source, !pendingReply) : null, [message.role, source, briefingThread, pendingReply, message.calendarReply]);
  const choice = useMemo(() => message.role === "assistant" && !briefingThread && !split && !main
    ? readChatChoice(source, !pendingReply) : null, [message.role, source, briefingThread, pendingReply, split, main]);
  const connect = main && message.connectKey && !savedOnly && !pendingReply ? message.connectKey : undefined;
  const markdown = connect ? source.split("\n```arca-connect\n")[0]!.trimEnd() : split?.markdown ?? choice?.markdown ?? source;
  const actionText = useMemo(() => connect || message.calendarReply ? markdown : message.role === "assistant" ? (readSplit(source, false) ?? readChatChoice(source, false))?.markdown ?? source : source,
    [message.role, source, connect, markdown, message.calendarReply]);
  if (message.note) return <li data-role="note" data-fresh={fresh || undefined}>
    <div className="chat-note" data-kind={message.note.kind}>
      <span>{t(message.note.kind === "result" ? "resultFrom" : "noteFrom").replace("{title}", message.note.fromTitle)}</span>
      <MarkdownContent source={message.markdown} variant="chat" data={data} onOpenFile={onOpenFile} />
    </div>
  </li>;
  const reaction = !briefingThread && message.role === "user" && !message.sender && !message.handedOff &&
    (!message.delivery || message.delivery === "sending" && !message.attachments?.length) ? arcaReaction(message.markdown) : null;
  const actions = !savedOnly && !briefingThread && !pendingReply && message.delivery !== "sending" && message.markdown
    ? <MessageActions text={actionText} noteKey={`${threadId}\u001f${message.id}`} data={data} onFork={forkRun && onFork ? () => onFork(forkRun) : undefined} onOpenNote={onOpenNote} />
    : null;
  // A reply can be nothing but a card or the work it hands off, and a message nothing but its files.
  const empty = !markdown && (message.role === "assistant" || Boolean(message.attachments?.length));
  // Why Arca wrote first stands with the time, so it always shows both.
  const why = message.reasons?.length ? reasonLine(message.reasons, t) : null;
  return <li data-role={message.role} data-fresh={fresh || undefined}>
    {(showTime || why) && !pendingReply && <div className="chat-time"><time dateTime={message.createdAt}>{dateAndTime(message.createdAt, lang)}</time>{why && <span>{why}</span>}</div>}
    {work.length > 0 && <WorkLog rows={work} running={pendingReply} onOpenThread={openThread} threadId={threadId} data={data} />}
    {data.renderHtml && work.some(row => row.htmlRender) && <HtmlRenders rows={work} load={(id) => data.renderHtml!(threadId, id)} />}
    {workingSince && !message.markdown ? <WorkingRow since={workingSince} />
      : <>
        {message.attachments?.length ? <MessageAttachments items={message.attachments}
          src={(item) => item.previewUrl ?? (savedOnly || item.id.startsWith("sending-") ? undefined : data.attachmentUrl?.(threadId, item.id))} /> : null}
        {!empty && <div className="chat-bubble" data-streaming={pendingReply || undefined}><span className="visually-hidden">{t(message.role === "user" ? "me" : "product")}</span>
          <div data-message-id={message.id} data-thread-id={threadId} data-source-revision={sourceRevision} data-message-text={message.markdown}><MarkdownContent source={markdown} variant="chat" data={data} onOpenFile={onOpenFile} /></div>
        </div>}
        {connect && <ChatConnect key={connect} data={data} card={connect} latest={Boolean(latest) && !choiceDisabled} respond={text => onChoose(text, connect)} />}
        {choice?.card && <ChatChoiceCard card={choice.card} onChoose={onChoose} disabled={choiceDisabled} />}
        {!savedOnly && main && message.role === "assistant" && !pendingReply && <ReplyWork data={data} replyId={message.id} split={split?.split} chat={main} onOpen={openThread} />}
        {!savedOnly && !briefingThread && message.delivery === "queued" && message.runId && <QueueControls key={message.runId} message={message} run={message.runId} update={updateQueued} queue={queue} sendNow={canSteerNow} />}
        {!reaction && actions}
        {!briefingThread && message.delivery === "sending" && <small className="queue-controls">{t("chatSending")}</small>}
        {!briefingThread && message.delivery === "steered" && <small className="queue-controls">{t("queueSteered")}</small>}
        {message.sender === "arca" && <small className="queue-controls">{t("askFollowUpSent")}</small>}
        {message.handedOff && <small className="queue-controls">{t("handedOffFrom")}</small>}
        {reaction && <div className="chat-reaction-row">
          {actions}
          <ArcaReaction id={reaction} fresh={fresh} label={t("chatReacted").replace("{reaction}", t(reactionName(reaction)))} />
        </div>}
        {workingSince && <WorkingRow since={workingSince} />}
        {message.briefing && !pendingReply && <BriefingAside message={message} data={data} onAsk={briefingThread ? onAskAbout : undefined} />}
        {checkpoint}
      </>}
  </li>;
});

function QueueControls({ message, run, update, queue, sendNow }: { message: ChatMessage; run: string; update: ChatState["updateQueued"]; queue?: string[]; sendNow?: boolean }) {
  const { t } = useLanguage();
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const position = queue?.indexOf(run) ?? -1;
  const act = async (action: Parameters<ChatState["updateQueued"]>[1]) => { setSaving(true); setFailed(!await update(run, action)); setSaving(false); };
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
      {sendNow && <button type="button" disabled={saving} onClick={() => void act({ type: "send_now" })}>{t("queueSendNow")}</button>}
      {position > 0 && <button type="button" disabled={saving} onClick={() => void act({ type: "reorder", before: queue![position - 1]! })}>{t("queueMoveUp")}</button>}
      {position >= 0 && position < queue!.length - 1 && <button type="button" disabled={saving} onClick={() => void act({ type: "reorder", before: queue![position + 2] ?? null })}>{t("queueMoveDown")}</button>}
      <button type="button" disabled={saving} onClick={() => void apply()}>{t("cancel")}</button>
    </> : <>
      <textarea aria-label={t("queuedEdit")} value={draft} onChange={e => setDraft(e.target.value)} />
      <button type="button" disabled={saving || !draft.trim()} onClick={() => void apply(draft)}>{t("queueSave")}</button>
      <button type="button" disabled={saving} onClick={() => setDraft(null)}>{t("cancel")}</button>
    </>}
    {failed && <span role="alert">{t("queueUpdateError")}</span>}
  </div>;
}

/// Where a new chat in a project runs: its folder or a new worktree of it.
function RunsIn({ data, chat }: { data: DesktopData; chat: ChatState }) {
  const { t } = useLanguage();
  const project = chat.projects.find(({ id }) => id === chat.target.projectId);
  if (!project) return null;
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
  const reuse = chat.target.worktreePath ?? null;
  const setBaseRef = chat.setBaseRef;
  const [reload, setReload] = useState(0);
  const [cleaned, setCleaned] = useState<{ removed: number; kept: number } | "error" | null>(null);
  const [confirmCleanup, setConfirmCleanup] = useState(false);
  useEffect(() => {
    const abort = new AbortController();
    setFound(null);
    setOpen(false);
    data.projectBranches!(projectId, abort.signal).then(
      (value) => { if (!abort.signal.aborted) setFound(value); },
      () => { if (!abort.signal.aborted) setFound("error"); });
    return () => abort.abort();
  }, [data, projectId, reload]);
  // A remembered worktree that is gone, or now used by a thread, falls back to a new worktree.
  useEffect(() => {
    if (reuse && found && found !== "error" && !found.worktrees?.some((w) => w.path === reuse && !w.inUse)) chat.setWorktreePath(null);
  }, [reuse, found, chat]);
  // A remembered pick that no longer exists falls back to the current branch.
  useEffect(() => {
    if (baseRef && found && found !== "error" && !found.branches.includes(baseRef)) setBaseRef(null);
  }, [baseRef, found, setBaseRef]);
  if (found === "error") return <p className="runs-in" role="alert">{t("baseBranchError")}</p>;
  if (!found) return <p className="runs-in" role="status">{t("gitLoadingBranches")}</p>;
  const shown = baseRef ?? found.current;
  const needle = filter.trim().toLowerCase();
  const names = found.branches.filter((name) => name.toLowerCase().includes(needle));
  const free = found.worktrees?.filter((w) => !w.inUse) ?? [];
  const reused = free.find((w) => w.path === reuse);
  const cleanup = async () => {
    if (!data.cleanupWorktrees) return;
    try {
      const done = await data.cleanupWorktrees(projectId);
      setCleaned({ removed: done.removed.length, kept: done.kept.length });
      setReload((n) => n + 1);
    } catch { setCleaned("error"); }
  };
  return <div className="base-branch">
    <div className="runs-in"><span>{t("baseBranch")}</span>
      <button type="button" className="git-branch" aria-label={t("baseBranchPick")} aria-expanded={open} disabled={found.branches.length < 2 && !free.length}
        onClick={() => { setOpen(!open); setFilter(""); }}>{reused ? t("worktreeReuseShown").replace("{branch}", reused.branch) : shown ?? t("gitDetached")}</button></div>
    {open && <>
      {found.branches.length > 8 && <SearchField compact aria-label={t("baseBranchFilter")} placeholder={t("baseBranchFilter")}
        value={filter} onChange={(event) => setFilter(event.target.value)} />}
      <ul className="git-branches" aria-label={t("gitBranchList")}>{names.length === 0 ? <li className="runs-in">{t("baseBranchNone")}</li> : names.map((name) =>
        <li key={name}><button type="button" className="changed-action" aria-current={(!reused && name === shown) || undefined}
          onClick={() => { setBaseRef(name === found.current ? null : name); setOpen(false); }}>{name}</button></li>)}</ul>
      {free.length > 0 && <>
        <p className="runs-in">{t("worktreeExisting")}</p>
        <ul className="git-branches" aria-label={t("worktreeExisting")}>{free.map((w) =>
          <li key={w.path}><button type="button" className="changed-action" title={w.path} aria-current={w.path === reuse || undefined}
            onClick={() => { chat.setWorktreePath(w.path); setOpen(false); }}>{w.branch}</button></li>)}</ul>
        {data.cleanupWorktrees && (confirmCleanup
          ? <div className="thread-confirm" role="alertdialog" aria-label={t("worktreeCleanup")}>
            <p>{t("worktreeCleanupConfirm").replace("{count}", String(free.length))}</p>
            <ul className="git-branches">{free.map((w) => <li key={w.path} className="runs-in" title={w.path}>{w.path}</li>)}</ul>
            <div>
              <button type="button" className="button" onClick={() => setConfirmCleanup(false)}>{t("cancel")}</button>
              <button type="button" className="button danger" onClick={() => { setConfirmCleanup(false); void cleanup(); }}>{t("worktreeCleanup")}</button>
            </div></div>
          : <button type="button" className="text-button" onClick={() => setConfirmCleanup(true)}>{t("worktreeCleanup")}</button>)}
      </>}</>}
    {cleaned && <p className="runs-in" role="status">{cleaned === "error" ? t("worktreeCleanupError")
      : t("worktreeCleaned").replace("{removed}", String(cleaned.removed)).replace("{kept}", String(cleaned.kept))}</p>}
  </div>;
}

/** The character at the top of the chat. Stroke or poke it to pet it; "My Arca" opens from the small
 *  pencil beside it (or a right-click), anchored below, so a click never steals the petting. */
function CharacterButton({ size, mood }: { size: "hero" | "avatar"; mood: "idle" | "thinking" }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  const stage = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => { setOpen(false); trigger.current?.focus(); }, []);
  return (
    <div className="character-anchor" data-size={size}>
      <div ref={stage} className="character-stage" onContextMenu={(event) => { event.preventDefault(); setOpen(true); }}>
        <ArcaPet size={size} mood={mood} />
        <button ref={trigger} type="button" className="character-edit" aria-label={t("characterEditorOpen")} title={t("characterEditorOpen")}
          aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="edit" /></button>
      </div>
      {open && <CharacterPopover anchor={stage} onClose={close} />}
    </div>
  );
}
