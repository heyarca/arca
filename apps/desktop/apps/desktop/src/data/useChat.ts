import { pollWhileVisible } from "./visiblePolling";
import { useCallback, useEffect, useRef, useState } from "react";
import type { ChatActivity, ChatMessage, ChatProject, ChatSelection, ChatThread, ChatUpload, DesktopData, ProjectChange, QueueAction, ThreadAction } from "./contract";
import { dropFiles } from "./sidebarDrafts";
import { mainThreadId, setSidebarPrefs } from "./sidebarPrefs";
import { findProjectLogo } from "./threadCards";
import { titledMainThread } from "./threadSections";
import { hasUnseenCompletion, hasUnseenFailure } from "./threadStatus";

export type ChatThreadList = ChatThread[] | "error" | null;
const LIST_POLL_MS = 4000;
export type ChatThreadMessages = ChatMessage[] | "error" | null;

export type PendingReply = {
  markdown: string;
  replies: ChatMessage[];
  /** Work-log rows of the turn in flight, in arrival order (updates replace by id). */
  activity: ChatActivity[];
  createdAt: string;
  failed: boolean;
  creationFailed?: boolean;
} | null;

/// The Chat screen's thread state: the history list, the open thread's stored
/// messages, and one turn in flight. A turn streams keyed replies or legacy
/// text deltas. On failure, the saved user message stays in the thread.
/// `showing`: the chat screen is the one on view. The open thread is only read, and marked seen, while it is.
export function useChat(data: DesktopData, showing = true) {
  const [threads, setThreads] = useState<ChatThreadList>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [messages, setMessages] = useState<ChatThreadMessages>(null);
  const [pending, setPending] = useState<PendingReply>(null);
  const [activity, setActivity] = useState<ChatActivity[]>([]);
  const [detail, setDetail] = useState<ChatThread | null>(null);
  const [opening, setOpening] = useState<{ status: "loading" | "failed"; saved?: ChatThread } | null>(null);
  const [projects, setProjects] = useState<ChatProject[]>([]);
  /// Where the next new chat runs: a project folder (or a new worktree of it), else Scratch.
  const [target, setTarget] = useState<{ projectId: string | null; workspace: "folder" | "worktree"; baseRef: string | null; worktreePath?: string | null }>({ projectId: null, workspace: "folder", baseRef: null });
  const targetRef = useRef(target);
  targetRef.current = target;
  const mounted = useRef(true);
  const selectedRef = useRef<string | null>(null);
  const sendingRef = useRef(false);
  const viewGeneration = useRef(0);
  const dispatchReady = useRef<Promise<string | null> | null>(null);
  const waitingFollowUps = useRef(new Map<string, { generation: number; cancel: () => void }>());
  const followUps = useRef(new Map<string, Promise<boolean>>());
  const [outgoing, setOutgoing] = useState<{ generation: number; message: ChatMessage }[]>([]);
  const snapshotRequest = useRef(0);
  const [followUpError, setFollowUpError] = useState(false);
  const detailRef = useRef(detail);
  detailRef.current = detail;
  const [following, setFollowing] = useState(false);
  const [archived, setArchived] = useState<ChatThread[] | "error" | null>(null);
  const [actionFailed, setActionFailed] = useState(false);
  const [keptWorktree, setKeptWorktree] = useState<string | null>(null);
  const refresh = useCallback(async (id: string) => {
    if (id !== selectedRef.current) throw new Error("chat view changed");
    const generation = viewGeneration.current;
    const request = ++snapshotRequest.current;
    const thread = await data.readChatThread(id);
    if (mounted.current && generation === viewGeneration.current && selectedRef.current === id && request === snapshotRequest.current) {
      setMessages(thread.messages);
      setActivity(thread.activity ?? []);
      setDetail(thread);
      setOpening(null);
    }
    return thread;
  }, [data]);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => { selectedRef.current = selectedId; }, [selectedId]);

  // The daemon keeps which chat is the main one. This window used to, so it hands its choice over
  // once and keeps a copy of the answer. A failed try is repeated with the next poll.
  const claimed = useRef(false);
  const claimMain = useCallback(async (rows: ChatThread[]) => {
    if (claimed.current) return;
    claimed.current = true;
    const former = mainThreadId() ?? titledMainThread(rows)?.id ?? null;
    try {
      const main = data.claimMainChat ? (await data.claimMainChat(former)).threadId : former;
      if (main !== mainThreadId()) setSidebarPrefs({ mainThread: main });
    } catch { claimed.current = false; }
  }, [data]);

  const loadThreads = useCallback(async () => {
    try {
      const value = await data.listChatThreads();
      void claimMain(value);
      // The list is polled: an unchanged answer leaves the sidebar alone.
      if (mounted.current) setThreads((current) => Array.isArray(current) && JSON.stringify(current) === JSON.stringify(value) ? current : value);
    } catch {
      // A failed poll keeps the list the person is looking at.
      if (mounted.current) setThreads((current) => Array.isArray(current) ? current : "error");
    }
  }, [data, claimMain]);

  useEffect(() => { void loadThreads(); }, [loadThreads]);
  // The daemon can also start the main chat itself, when it has something to say first.
  const main = Array.isArray(threads) ? threads.find((row) => row.isMain && !row.archived)?.id : undefined;
  useEffect(() => { if (main && main !== mainThreadId()) setSidebarPrefs({ mainThread: main }); }, [main]);
  /// The project ids asked about so far; null until the list has been read once.
  const projectsRead = useRef<Set<string> | null>(null);
  /// The list has to be read (again). The poll below repeats it until that worked, also while the engine is still starting.
  const projectsDue = useRef(true);
  const projectRequest = useRef<{ controller: AbortController; done: Promise<void> } | null>(null);
  const loadProjects = useCallback(() => {
    if (!data.listProjects) return Promise.resolve();
    if (projectRequest.current) return projectRequest.current.done;
    const controller = new AbortController();
    const signal = controller.signal;
    const deadline = setTimeout(() => controller.abort(), 8000);
    const list = data.listProjects;
    let read = false;
    const done = (async () => {
      for (let attempt = 0; attempt < 3 && !signal.aborted; attempt++) {
        // Whatever makes the list due from here on may not be in this answer.
        projectsDue.current = false;
        try {
          const value = await list(signal);
          if (!signal.aborted) {
            read = true;
            projectsRead.current = new Set([...(projectsRead.current ?? []), ...value.map((project) => project.id)]);
            setProjects(value);
            setTarget((current) => current.workspace === "worktree" &&
              !value.some((project) => project.id === current.projectId && project.canWorktree)
              ? { ...current, workspace: "folder", baseRef: null } : current);
          }
          return;
        } catch {
          if (signal.aborted || attempt === 2) return;
          await new Promise<void>((resolve) => {
            const finish = () => { clearTimeout(timer); signal.removeEventListener("abort", finish); resolve(); };
            const timer = setTimeout(finish, 1000);
            signal.addEventListener("abort", finish, { once: true });
          });
        }
      }
    })().finally(() => {
      clearTimeout(deadline);
      if (projectRequest.current?.controller !== controller) return;
      projectRequest.current = null;
      if (!read) projectsDue.current = true;
    });
    projectRequest.current = { controller, done };
    return done;
  }, [data]);
  useEffect(() => {
    void loadProjects();
    return () => { projectRequest.current?.controller.abort(); projectRequest.current = null; };
  }, [loadProjects]);
  // The sidebar follows the engine: status, unread and the order change while a run works elsewhere.
  useEffect(() => pollWhileVisible(() => {
    void loadThreads();
    if (projectsDue.current) void loadProjects();
  }, LIST_POLL_MS, false), [loadThreads, loadProjects]);
  // A project added elsewhere (the phone, another window, an agent) shows up with the first chat in it.
  useEffect(() => {
    const known = projectsRead.current;
    if (!known || !Array.isArray(threads)) return;
    const fresh = threads.flatMap(({ projectId }) => projectId && !known.has(projectId) ? [projectId] : []);
    if (!fresh.length) return;
    // Asked once: a chat without a project belongs to one the list never names.
    for (const id of fresh) known.add(id);
    projectsDue.current = true;
    void loadProjects();
  }, [threads, loadProjects]);
  const addProject = useCallback(async () => {
    const added = await data.addProject?.();
    if (!added) return null;
    projectRequest.current?.controller.abort();
    projectRequest.current = null;
    await loadProjects();
    // The ref too, so a send right after picking the folder already runs there.
    targetRef.current = { projectId: added.id, workspace: "folder", baseRef: null };
    if (mounted.current) setTarget(targetRef.current);
    return added;
  }, [data, loadProjects]);

  /// Rename, move or remove a project; the project list and threads reload from the engine after.
  const changeProject = useCallback(async (id: string, change: () => Promise<unknown>, leaves = false) => {
    setActionFailed(false);
    try { if ((await change()) === false) return false; } catch { if (mounted.current) setActionFailed(true); return false; }
    projectRequest.current?.controller.abort();
    projectRequest.current = null;
    if (leaves && targetRef.current.projectId === id) {
      targetRef.current = { projectId: null, workspace: "folder", baseRef: null };
      if (mounted.current) setTarget(targetRef.current);
    }
    await Promise.all([loadProjects(), loadThreads()]);
    return true;
  }, [loadProjects, loadThreads]);

  const [archivedProjects, setArchivedProjects] = useState<ChatProject[] | null>(null);
  const loadArchivedProjects = useCallback(async () => {
    if (!data.listArchivedProjects) return;
    try { const value = await data.listArchivedProjects(); if (mounted.current) setArchivedProjects(value); }
    catch { if (mounted.current) setArchivedProjects([]); }
  }, [data]);
  /** Pin, icon, restore and the like; both project lists reload from the engine after. */
  const updateProject = useCallback(async (id: string, change: ProjectChange) => {
    const done = await changeProject(id, () => data.editProject!(id, change), change.remove === true);
    if (done && (change.remove || change.restore)) await loadArchivedProjects();
    return done;
  }, [data, changeProject, loadArchivedProjects]);
  /** Clone a repository, make a new repo, or turn a chat's folder into a project; the project list reloads after. */
  const projectAdded = useCallback(async (made: { id: string } | null) => {
    if (!made) return null;
    projectRequest.current?.controller.abort();
    projectRequest.current = null;
    await Promise.all([loadProjects(), loadThreads()]);
    return made;
  }, [loadProjects, loadThreads]);

  const reloadThreads = useCallback(() => {
    setThreads(null);
    projectRequest.current?.controller.abort();
    projectRequest.current = null;
    projectsRead.current = null;
    projectsDue.current = true;
    setProjects([]);
    setTarget({ projectId: null, workspace: "folder", baseRef: null });
    void loadProjects();
    void loadThreads();
  }, [loadThreads, loadProjects]);

  /** Marks a thread as seen (T3 `thread.visit`); the reserved Briefings thread and phone-only chats have no engine record. */
  const visit = useCallback(async (id: string, opened: boolean) => {
    if (!data.manageChatThread || id === "arca-briefings" || !/^[0-9a-f]{64}$/i.test(id)) return;
    try { await data.manageChatThread(id, { action: "visit", opened }); } catch { return; }
    await loadThreads();
  }, [data, loadThreads]);

  /// The empty composer on view starts the main chat: the ref for the message that goes out, the state for what shows.
  const startingMain = useRef(false);
  const [starting, setStarting] = useState(false);
  const startsMain = useCallback((on: boolean) => { startingMain.current = on; setStarting(on); }, []);
  const openThread = useCallback(async (id: string) => {
    const readSaved = id === "arca-briefings" ? undefined : data.readSavedChatThread;
    startsMain(false);
    const generation = ++viewGeneration.current;
    const currentView = () => mounted.current && viewGeneration.current === generation && selectedRef.current === id;
    dispatchReady.current = null;
    setFollowUpError(false);
    setFollowing(false);
    selectedRef.current = id;
    setSelectedId(id);
    const previousDetail = detailRef.current;
    setDetail(null);
    if (readSaved) {
      setMessages(null);
      setActivity([]);
      setOpening(previous => ({
        status: "loading",
        saved: previousDetail?.id === id ? previousDetail : previous?.saved?.id === id ? previous.saved : undefined,
      }));
      void readSaved(id).then(thread => {
        if (currentView() && thread.id === id) {
          setOpening(previous => previous && { ...previous, saved: thread });
        }
      }, () => {});
    } else {
      setOpening(null);
      void visit(id, true);
    }
    setPending(null);
    sendingRef.current = false;
    try {
      const thread = await data.readChatThread(id);
      if (currentView()) {
        setMessages(thread.messages);
        setActivity(thread.activity ?? []);
        setDetail(thread);
        setOpening(null);
        if (readSaved) void visit(id, true);
      }
    } catch {
      if (currentView()) {
        if (readSaved) {
          setOpening(previous => ({ ...previous, status: "failed" }));
        } else setMessages("error");
      }
    }
  }, [data, visit, startsMain]);

  const newChat = useCallback(() => {
    startsMain(false);
    viewGeneration.current++;
    dispatchReady.current = null;
    setFollowUpError(false);
    setFollowing(false);
    selectedRef.current = null;
    setSelectedId(null);
    setMessages(null);
    setActivity([]);
    setDetail(null);
    setOpening(null);
    setPending(null);
    sendingRef.current = false;
  }, [startsMain]);

  const loadArchived = useCallback(async () => {
    if (!data.listArchivedChatThreads) return;
    try {
      const value = await data.listArchivedChatThreads();
      if (mounted.current) setArchived(value);
    } catch {
      if (mounted.current) setArchived("error");
    }
  }, [data]);
  /// Rename, pin, archive or delete through the engine; the list reloads from the engine after.
  const changeThread = useCallback(async (id: string, change: () => Promise<void>, leaves: boolean) => {
    setActionFailed(false);
    try { await change(); } catch { if (mounted.current) setActionFailed(true); return false; }
    if (leaves && selectedRef.current === id) newChat();
    await Promise.all([loadThreads(), archived === null ? undefined : loadArchived()]);
    return true;
  }, [loadThreads, loadArchived, archived, newChat]);
  const manage = useCallback((id: string, action: ThreadAction) =>
    changeThread(id, () => data.manageChatThread!(id, action), action.action === "archive" || action.action === "settle" || action.action === "snooze"), [data, changeThread]);
  const remove = useCallback((id: string) => {
    setKeptWorktree(null);
    return changeThread(id, async () => {
      const result = await data.deleteChatThread(id);
      if (mounted.current && result?.keptWorktree) setKeptWorktree(result.keptWorktree);
    }, true);
  }, [data, changeThread]);
  /** How many runs archiving this thread cancels: the active one and every queued message. */
  const runsToCancel = useCallback(async (id: string) => {
    const thread = await data.readChatThread(id);
    return (thread.activeRunId ? 1 : 0) + thread.messages.filter((m) => m.delivery === "queued").length;
  }, [data]);
  /** The server stored a message under this id, so an unclear send went through. */
  const wasStored = useCallback(async (id: string, messageId: string) => {
    try {
      // A lost acknowledgement can race storage just like a window reload.
      // Each pending snapshot already waited five seconds for the send.
      for (;;) {
        const thread = await data.readChatThread(id);
        if (thread.messages.some(m => m.id === messageId)) return true;
        if (!thread.sendPending || !mounted.current) return false;
      }
    } catch { return false; }
  }, [data]);

  const send = useCallback(async (text: string, selection?: ChatSelection, onDelta?: (delta: string) => void,
    options?: {
      onAccepted?: () => void;
      /** The id the server stores the message under; the same id on a retry never posts it twice. */
      messageId?: string;
      /** Where it was typed, fixed at submit: this thread, else a new chat in this project and workspace. */
      where?: { projectId: string | null; workspace: "folder" | "worktree"; baseRef?: string | null; threadId: string | null };
      /** The new chat exists (called even after the view moved on). */
      onCreated?: (threadId: string) => void;
      /** The server took the message (called even after the view moved on). */
      onSaved?: () => void;
      followUp?: "queue" | "steer";
      /** Files sent with the message; `previewUrl` shows an image before the server has it. */
      attachments?: (ChatUpload & { previewUrl?: string })[];
    }) => {
    const trimmed = text.trim();
    const uploads = options?.attachments ?? [];
    if (!trimmed && uploads.length === 0) return false;
    const generation = viewGeneration.current;
    const currentView = () => mounted.current && viewGeneration.current === generation;
    // One id from the first submit on: a retry after an unclear result can never post twice.
    const messageId = options?.messageId ?? crypto.randomUUID();
    if (options?.followUp && data.sendFollowUp) {
      setFollowUpError(false);
      const sendFollowUp = data.sendFollowUp;
      const firstDispatch = dispatchReady.current;
      const selected = selectedRef.current;
      if (!firstDispatch && !selected) return false;
      const shouldSteer = options.followUp === "steer";
      const pinnedRun = shouldSteer ? detailRef.current?.activeRunId : null;
      setOutgoing(items => [...items, { generation, message: outgoingMessage(messageId, trimmed, uploads) }]);
      // Serialize storage of rapid follow-ups, independently of when the model finishes.
      // Until the request actually leaves the renderer, the daemon cannot
      // distinguish this Stop from an interruption of the previous message.
      let cancel!: () => void;
      const stopped = new Promise<null>(resolve => { cancel = () => resolve(null); });
      const waiting = waitingFollowUps.current;
      waiting.set(messageId, { generation, cancel });
      const id = firstDispatch ? await Promise.race([firstDispatch, stopped]) : selected;
      const sendToThread = async (id: string) => {
        try {
          const targetRunId = shouldSteer && (pinnedRun ?? (await data.readChatThread(id)).activeRunId);
          if (!waiting.delete(messageId)) return false;
          await sendFollowUp(id, trimmed, targetRunId
            ? { type: "steer_active", targetRunId }
            : { type: "queue_after_active" }, selection, uploads.length ? uploads : undefined, messageId);
        } catch {
          if (!await wasStored(id, messageId)) return false;
        }
        options.onAccepted?.();
        if (currentView()) {
          setFollowing(true);
        }
        return true;
      };
      let sent = false;
      if (id) {
        const previous = followUps.current.get(id);
        const dispatch = (async () => { await previous; return waiting.has(messageId) && sendToThread(id); })();
        followUps.current.set(id, dispatch);
        void dispatch.finally(() => {
          if (followUps.current.get(id) === dispatch) followUps.current.delete(id);
        });
        sent = await Promise.race([dispatch, stopped]) ?? false;
      }
      waiting.delete(messageId);
      if (sent && id && currentView()) await refresh(id).catch(() => {});
      setOutgoing(items => items.filter(item => item.message.id !== messageId));
      if (!sent && currentView()) setFollowUpError(true);
      return sent;
    }
    if (sendingRef.current) return false;
    setFollowUpError(false);
    let dispatched!: (threadId: string | null) => void;
    dispatchReady.current = new Promise<string | null>((resolve) => { dispatched = resolve; });
    sendingRef.current = true;
    setPending({ markdown: "", replies: [], activity: [], createdAt: new Date().toISOString(), failed: false });
    const fixed = options?.where;
    let creating = !(fixed ? fixed.threadId : selectedRef.current);
    let saved = false;
    let sentIn: string | null = null;
    const save = () => {
      dispatched(sentIn);
      if (saved) return;
      saved = true;
      // The server took it: "Sending…" ends here, not when the whole reply is done.
      if (currentView()) setMessages((existing) => Array.isArray(existing) ? existing.map((m) => m.id === messageId && m.delivery === "sending" ? delivered(m) : m) : existing);
      options?.onSaved?.();
      options?.onAccepted?.();
    };
    try {
      let open = fixed ? fixed.threadId : selectedRef.current;
      if (!open) {
        const where = fixed ?? targetRef.current;
        // The first message of "Main chat" makes the thread that stays the main chat.
        const asMain = startingMain.current;
        const created = await data.createChatThread({ title: trimmed || uploads[0]!.name, ...selection, ...(asMain ? { main: true } : {}), projectId: where.projectId ?? undefined, workspace: where.workspace, ...(where.workspace === "worktree" && where.baseRef ? { baseRef: where.baseRef } : {}),
          ...(where.workspace === "worktree" && "worktreePath" in where && where.worktreePath ? { worktreePath: where.worktreePath } : {}) });
        options?.onCreated?.(created.id);
        if (asMain) { startsMain(false); setSidebarPrefs({ mainThread: created.id }); }
        if (!currentView()) { void loadThreads(); return false; }
        creating = false;
        open = created.id;
        setDetail(created);
        setActivity([]);
        setMessages([]);
        selectedRef.current = open;
        if (mounted.current) setSelectedId(open);
      }
      const threadId = open;
      sentIn = open;
      if (currentView()) {
        setMessages((existing) => upsert(Array.isArray(existing) ? existing : [], outgoingMessage(messageId, trimmed, uploads)));
      }
      const onReply = onDelta ? undefined : (message: ChatMessage) => {
        save();
        if (currentView() && message.markdown) {
          setPending((current) => current ? { ...current, replies: upsert(current.replies, message) } : current);
        }
      };
      await data.sendChatMessage(threadId, trimmed, (delta) => {
        // A streamed reply proves the server took the user turn even if its dispatch
        // callback was delayed. The composer must not wait for the model to finish.
        save();
        if (currentView()) {
          onDelta?.(delta);
          setPending((current) => (current ? { ...current, markdown: current.markdown + delta } : current));
        }
      }, selection, (row) => {
        save();
        if (currentView()) {
          setPending((current) => current ? { ...current, activity: upsert(current.activity, row) } : current);
        }
      }, save, messageId, uploads.length ? uploads : undefined, onReply);
      save();
      // The stored thread is the truth once the reply is persisted.
      if (currentView() && selectedRef.current === threadId) {
        await refresh(threadId);
        // The engine captures the turn's checkpoint just after the run settles; read the changed files once more.
        setTimeout(() => {
          if (!currentView() || selectedRef.current !== threadId) return;
          void refresh(threadId).catch(() => {});
        }, 2500);
      }
      if (currentView()) setPending(null);
      void loadThreads();
      void loadProjects();
      return currentView();
    } catch {
      // An unclear result: the server may hold it anyway; otherwise the draft stays for a retry.
      // The reply failed either way; only a message the server never took goes back to the composer.
      if (!saved && sentIn && await wasStored(sentIn, messageId)) save();
      if (!saved && currentView()) setMessages((existing) => Array.isArray(existing) ? existing.filter((m) => m.id !== messageId) : existing);
      // Creation failures leave the composer and the source thread available for retry.
      if (currentView()) {
        setPending((current) => (current ? { ...current, failed: true, creationFailed: creating } : { markdown: "", replies: [], activity: [], createdAt: new Date().toISOString(), failed: true }));
      }
      void loadThreads();
      if (creating) void loadProjects();
      return false;
    } finally {
      dispatched(null);
      if (currentView()) {
        dispatchReady.current = null;
        sendingRef.current = false;
      }
    }
  }, [data, loadThreads, loadProjects, refresh, wasStored, startsMain]);

  // A run that finishes in the thread being read is seen, at once or when the person comes back to the
  // window: mark it visited once per result.
  const seenResult = useRef("");
  useEffect(() => {
    const open = selectedId && Array.isArray(threads) ? threads.find((row) => row.id === selectedId) : undefined;
    if (opening || !showing || !open || !(hasUnseenCompletion(open) || hasUnseenFailure(open))) return;
    const key = `${open.id}:${open.latestRun?.completedAt}`;
    const see = () => {
      if (!document.hasFocus() || seenResult.current === key) return;
      seenResult.current = key;
      void visit(open.id, false);
    };
    see();
    window.addEventListener("focus", see);
    return () => window.removeEventListener("focus", see);
  }, [threads, selectedId, visit, showing, opening]);

  // Chat-event pipe: a committed message (a question, or a published briefing)
  // refreshes the open thread's stored messages in place and the thread list,
  // so the new content appears without switching conversations.
  useEffect(() => {
    let version = 0;
    const stop = data.chatAlerts?.onQuestionsChanged(threadId => {
      void loadThreads();
      if (selectedRef.current !== threadId) return;
      const latest = ++version;
      void data.readChatThread(threadId).then(thread => {
        if (latest === version && selectedRef.current === threadId) {
          setDetail(thread);
          setMessages(thread.messages);
          setActivity(thread.activity ?? []);
          setOpening(null);
        }
      }, () => undefined);
    });
    return () => { ++version; stop?.(); };
  }, [data, loadThreads]);
  // The composer is already visible while the selected thread's detail is loading.
  const listed = selectedId && Array.isArray(threads) ? threads.find(t => t.id === selectedId) : null;
  const running = detail?.sendPending === true || isChatTurnInProgress(detail ?? listed ?? null);
  const hasPending = pending !== null;
  useEffect(() => {
    if (!selectedId || opening?.status === "loading" || (!following && (!running || hasPending))) return;
    let reading = false;
    const generation = viewGeneration.current;
    const tick = async () => {
      if (reading) return;
      reading = true;
      try {
        const thread = await refresh(selectedId);
        if (mounted.current && viewGeneration.current === generation && !isChatTurnInProgress(thread)) setFollowing(false);
      } finally { reading = false; }
    };
    return pollWhileVisible(() => { void tick().catch(() => {}); }, 1000, false);
  }, [running, selectedId, hasPending, following, opening, refresh]);

  const updateQueued = useCallback(async (run: string, action: QueueAction) => {
    const id = selectedRef.current;
    const generation = viewGeneration.current;
    if (!id || !data.updateQueued) return false;
    try { await data.updateQueued(id, run, action); }
    catch { if (viewGeneration.current === generation) await refresh(id).catch(() => {}); return false; }
    if (viewGeneration.current === generation) await refresh(id).catch(() => {});
    return true;
  }, [data, refresh]);

  return {
    threads, loadThreads, refresh, running,
    archived, loadArchived, listArchived: Boolean(data.listArchivedChatThreads), actionFailed,
    manage: data.manageChatThread ? manage : undefined,
    remove, runsToCancel,
    searchMessages: data.searchChatThreads,
    isCurrentView: (generation: number) => mounted.current && viewGeneration.current === generation,
    reloadThreads,
    viewGeneration: viewGeneration.current,
    selectedId,
    /** The empty composer on view starts the main chat. */
    startingMain: starting && !selectedId,
    /** The main chat Arca just started itself, while the empty one was on view here. */
    startedMain: starting && !selectedId && !pending ? main : undefined,
    openThread,
    newChat,
    messages,
    activity,
    detail,
    saved: opening?.saved?.id === selectedId && detail?.id !== selectedId ? opening?.saved : undefined,
    opening: detail?.id === selectedId ? null : opening?.status,
    projects,
    addProject: data.addProject ? addProject : undefined,
    cloneProject: data.cloneProject ? async (url: string) => projectAdded(await data.cloneProject!(url)) : undefined,
    createProject: data.createProject ? async (name: string) => projectAdded(await data.createProject!(name)) : undefined,
    projectFromThread: data.projectFromThread ? async (id: string) => { const made = await projectAdded(await data.projectFromThread!(id)); return made; } : undefined,
    /// Files dropped on a sidebar row (the row has just opened that chat): hand them to its composer once it shows.
    attachFiles: data.attachmentUrl ? (id: string, files: File[]) => {
      const started = Date.now();
      const deliver = () => {
        if (selectedRef.current !== id || Date.now() - started > 5000) { if (selectedRef.current === id) dropFiles(id, files); return; }
        if (detailRef.current?.id === id) { requestAnimationFrame(() => dropFiles(id, files)); return; }
        setTimeout(deliver, 50);
      };
      deliver();
    } : undefined,
    archivedProjects, loadArchivedProjects, listArchivedProjects: Boolean(data.listArchivedProjects),
    updateProject: data.editProject ? updateProject : undefined,
    renameProject: data.editProject ? (id: string, title: string) => changeProject(id, () => data.editProject!(id, { title })) : undefined,
    removeProject: data.editProject ? (id: string) => changeProject(id, () => data.editProject!(id, { remove: true }), true) : undefined,
    moveProject: data.moveProject ? (id: string) => changeProject(id, () => data.moveProject!(id)) : undefined,
    revealProject: data.revealProject,
    /** "Copy as text" and "Share as text…" in a chat's menu: the whole chat, then the clipboard or the Mac's share menu. */
    readThread: data.readChatThread, copyText: data.copyMarkdownCode, shareText: data.shareText,
    /** A logo image found in the project folder (favicon, app icon, logo), as a loadable URL; null when there is none. */
    projectLogo: data.listFiles && data.markdownImageUrl ? (project: ChatProject) => projectLogo(data, project) : undefined,
    target,
    /** "Main chat" before there is one: a plain new chat whose first message becomes the main chat. */
    startMain: () => {
      // A blank plain chat already on view becomes it as it is, with what is being typed or sent.
      if (selectedRef.current || targetRef.current.projectId) {
        newChat();
        targetRef.current = { projectId: null, workspace: "folder", baseRef: null };
        setTarget(targetRef.current);
      }
      startsMain(true);
    },
    /// Opens a new chat in this project (null: Scratch).
    newChatIn: (projectId: string | null) => {
      // A project's settings choose where its new chats start, and with which model (the picker reads it on the next open).
      const project = projects.find((p) => p.id === projectId);
      const workspace = project?.defaultThreadEnvMode === "worktree" && project.canWorktree ? "worktree" : "folder";
      setTarget({ projectId, workspace, baseRef: null });
      if (project?.defaultModelSelection) {
        try { localStorage.setItem("arcaThreadModel:new", JSON.stringify({ provider: project.defaultModelSelection.instanceId, model: project.defaultModelSelection.model })); } catch { /* per-viewer only */ }
        window.dispatchEvent(new Event("arca:new-chat-model"));
      }
    },
    setWorkspace: (workspace: "folder" | "worktree") => setTarget((current) => ({ ...current, workspace, baseRef: null, worktreePath: null })),
    /// The branch a new worktree starts from (null: the project's current branch).
    setBaseRef: (baseRef: string | null) => setTarget((current) => ({ ...current, baseRef, worktreePath: null })),
    /// Reuse this existing worktree of the project instead of making a new one (null: make one).
    setWorktreePath: (worktreePath: string | null) => setTarget((current) => ({ ...current, worktreePath, baseRef: null })),
    /// The worktree a deleted chat left behind because it held unsaved changes.
    keptWorktree, dismissKeptWorktree: () => setKeptWorktree(null),
    pending,
    following, followUpError, updateQueued,
    outgoing: outgoing.filter(item => item.generation === viewGeneration.current).map(item => item.message),
    send,
    stop: selectedId && data.stopChatRun ? async () => {
      const waiting = waitingFollowUps.current;
      const last = Array.from(waiting).reverse().find(([, row]) => row.generation === viewGeneration.current);
      if (!last) return data.stopChatRun!(selectedId);
      waiting.delete(last[0]);
      last[1].cancel();
    } : undefined,
    /// A running turn accepts follow-ups; a failed turn accepts a new send.
    busy: running || (pending !== null && !pending.failed),
  };
}

// One lookup per project folder for the app's lifetime; a failed lookup reads as "no logo".
const logos = new WeakMap<DesktopData, Map<string, Promise<string | null>>>();
function projectLogo(data: DesktopData, project: ChatProject) {
  let cache = logos.get(data);
  if (!cache) logos.set(data, cache = new Map());
  const key = `${project.id}\u0000${project.workspaceRoot}`;
  let found = cache.get(key);
  if (!found) {
    const scope = `project:${project.id}`;
    found = findProjectLogo((dir) => data.listFiles!(scope, dir))
      .then((path) => path ? data.markdownImageUrl!(path, "", scope) : null, () => null);
    cache.set(key, found);
  }
  return found;
}

// Turn states used by arca-harnessd desktop_chat::turns::in_progress.
function isChatTurnInProgress(thread: ChatThread | null) {
  return ["preparing", "queued", "starting", "running", "waiting"].includes(thread?.status ?? "");
}

function outgoingMessage(id: string, text: string, files: (ChatUpload & { previewUrl?: string })[]): ChatMessage {
  return {
    id, role: "user", markdown: text, createdAt: new Date().toISOString(), delivery: "sending",
    ...(files.length ? { attachments: files.map((file, i) => ({
      id: `sending-${i}`, type: file.type, name: file.name, mimeType: file.mimeType, sizeBytes: file.file.size, previewUrl: file.previewUrl,
    })) } : {}),
  };
}

function delivered(message: ChatMessage): ChatMessage {
  const rest = { ...message };
  delete rest.delivery;
  return rest;
}

function upsert<Row extends { id: string }>(rows: Row[], row: Row): Row[] {
  const index = rows.findIndex(({ id }) => id === row.id);
  if (index < 0) return [...rows, row];
  const next = rows.slice();
  next[index] = row;
  return next;
}
