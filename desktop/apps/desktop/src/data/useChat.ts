import { pollWhileVisible } from "./visiblePolling";
import { useCallback, useEffect, useRef, useState } from "react";
import type { ChatActivity, ChatMessage, ChatProject, ChatSelection, ChatThread, DesktopData } from "./contract";

export type ChatThreadList = ChatThread[] | "error" | null;
export type ChatThreadMessages = ChatMessage[] | "error" | null;

export type PendingReply = {
  markdown: string;
  /** Work-log rows of the turn in flight, in arrival order (updates replace by id). */
  activity: ChatActivity[];
  createdAt: string;
  failed: boolean;
  creationFailed?: boolean;
} | null;

/// The Chat screen's thread state: the history list, the open thread's stored
/// messages, and one streaming reply in flight. A send either streams deltas
/// into the pending reply or, on failure, keeps the saved user message and
/// reports the failure until the next send.
export function useChat(data: DesktopData) {
  const [threads, setThreads] = useState<ChatThreadList>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [messages, setMessages] = useState<ChatThreadMessages>(null);
  const [pending, setPending] = useState<PendingReply>(null);
  const [activity, setActivity] = useState<ChatActivity[]>([]);
  const [detail, setDetail] = useState<ChatThread | null>(null);
  const [projects, setProjects] = useState<ChatProject[]>([]);
  /// Where the next new chat runs: a project folder (or a new worktree of it), else Scratch.
  const [target, setTarget] = useState<{ projectId: string | null; workspace: "folder" | "worktree" }>({ projectId: null, workspace: "folder" });
  const targetRef = useRef(target);
  targetRef.current = target;
  const mounted = useRef(true);
  const selectedRef = useRef<string | null>(null);
  const sendingRef = useRef(false);
  const viewGeneration = useRef(0);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => { selectedRef.current = selectedId; }, [selectedId]);

  const loadThreads = useCallback(async () => {
    try {
      const value = await data.listChatThreads();
      if (mounted.current) setThreads(value);
    } catch {
      if (mounted.current) setThreads("error");
    }
  }, [data]);

  useEffect(() => { void loadThreads(); }, [loadThreads]);
  const projectRequest = useRef<{ controller: AbortController; done: Promise<void> } | null>(null);
  const loadProjects = useCallback(() => {
    if (!data.listProjects) return Promise.resolve();
    if (projectRequest.current) return projectRequest.current.done;
    const controller = new AbortController();
    const signal = controller.signal;
    const deadline = setTimeout(() => controller.abort(), 8000);
    const list = data.listProjects;
    const done = (async () => {
      for (let attempt = 0; attempt < 3 && !signal.aborted; attempt++) {
        try {
          const value = await list(signal);
          if (!signal.aborted) {
            setProjects(value);
            setTarget((current) => current.workspace === "worktree" &&
              !value.some((project) => project.id === current.projectId && project.canWorktree)
              ? { ...current, workspace: "folder" } : current);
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
      if (projectRequest.current?.controller === controller) projectRequest.current = null;
    });
    projectRequest.current = { controller, done };
    return done;
  }, [data]);
  useEffect(() => {
    void loadProjects();
    return () => { projectRequest.current?.controller.abort(); projectRequest.current = null; };
  }, [loadProjects]);
  const addProject = useCallback(async () => {
    const added = await data.addProject?.();
    if (!added) return null;
    projectRequest.current?.controller.abort();
    projectRequest.current = null;
    await loadProjects();
    // The ref too, so a send right after picking the folder already runs there.
    targetRef.current = { projectId: added.id, workspace: "folder" };
    if (mounted.current) setTarget(targetRef.current);
    return added;
  }, [data, loadProjects]);

  const reloadThreads = useCallback(() => {
    setThreads(null);
    projectRequest.current?.controller.abort();
    projectRequest.current = null;
    setProjects([]);
    setTarget({ projectId: null, workspace: "folder" });
    void loadProjects();
    void loadThreads();
  }, [loadThreads, loadProjects]);

  const openThread = useCallback(async (id: string) => {
    viewGeneration.current++;
    selectedRef.current = id;
    setSelectedId(id);
    setDetail(null);
    setMessages(null);
    setPending(null);
    sendingRef.current = false;
    try {
      const thread = await data.readChatThread(id);
      if (mounted.current && selectedRef.current === id) { setMessages(thread.messages); setActivity(thread.activity ?? []); setDetail(thread); }
    } catch {
      if (mounted.current && selectedRef.current === id) setMessages("error");
    }
  }, [data]);

  const newChat = useCallback(() => {
    viewGeneration.current++;
    selectedRef.current = null;
    setSelectedId(null);
    setMessages(null);
    setActivity([]);
    setDetail(null);
    setPending(null);
    sendingRef.current = false;
  }, []);

  const send = useCallback(async (text: string, selection?: ChatSelection, onDelta?: (delta: string) => void,
    options?: {
      onAccepted?: () => void; onDispatched?: () => void; onCompleted?: (reply: string) => void;
      /** The id the server stores the message under; the same id on a retry never posts it twice. */
      messageId?: string;
      /** Where it was typed, fixed at submit: this thread, else a new chat in this project and workspace. */
      where?: { projectId: string | null; workspace: "folder" | "worktree"; threadId: string | null };
      /** The new chat exists (called even after the view moved on). */
      onCreated?: (threadId: string) => void;
      /** The server took the message (called even after the view moved on). */
      onSaved?: () => void;
    }) => {
    const trimmed = text.trim();
    if (!trimmed || sendingRef.current) return false;
    const generation = viewGeneration.current;
    const currentView = () => mounted.current && viewGeneration.current === generation;
    sendingRef.current = true;
    setPending({ markdown: "", activity: [], createdAt: new Date().toISOString(), failed: false });
    const fixed = options?.where;
    let creating = !(fixed ? fixed.threadId : selectedRef.current);
    let saved = false;
    const save = () => { if (!saved) { saved = true; options?.onSaved?.(); } };
    try {
      let open = fixed ? fixed.threadId : selectedRef.current;
      if (!open) {
        const where = fixed ?? targetRef.current;
        const created = await data.createChatThread({ title: trimmed, ...selection, projectId: where.projectId ?? undefined, workspace: where.workspace });
        options?.onCreated?.(created.id);
        if (!currentView()) { void loadThreads(); return false; }
        creating = false;
        open = created.id;
        setDetail(created);
        setActivity([]);
        setMessages([]);
        selectedRef.current = open;
        if (mounted.current) setSelectedId(open);
      }
      options?.onAccepted?.();
      const threadId = open;
      if (currentView()) {
        setMessages((existing) => [...(Array.isArray(existing) ? existing : []), {
          id: `sending-${options?.messageId ?? crypto.randomUUID()}`,
          role: "user",
          markdown: trimmed,
          createdAt: new Date().toISOString(),
        }]);
      }
      const result = await data.sendChatMessage(threadId, trimmed, (delta) => {
        if (currentView()) {
          onDelta?.(delta);
          setPending((current) => (current ? { ...current, markdown: current.markdown + delta } : current));
        }
      }, selection, (row) => {
        if (currentView()) {
          setPending((current) => current ? { ...current, activity: upsert(current.activity, row) } : current);
        }
      }, () => { save(); if (currentView()) options?.onDispatched?.(); }, options?.messageId);
      save();
      if (currentView()) options?.onCompleted?.(result.markdown);
      // The stored thread is the truth once the reply is persisted.
      if (currentView() && selectedRef.current === threadId) {
        const thread = await data.readChatThread(threadId);
        if (currentView() && selectedRef.current === threadId) { setMessages(thread.messages); setActivity(thread.activity ?? []); setDetail(thread); }
        // The engine captures the turn's checkpoint just after the run settles; read the changed files once more.
        setTimeout(() => {
          if (!currentView() || selectedRef.current !== threadId) return;
          data.readChatThread(threadId).then((later) => { if (currentView() && selectedRef.current === threadId) setDetail(later); }, () => undefined);
        }, 2500);
      }
      if (currentView()) setPending(null);
      void loadThreads();
      void loadProjects();
      return currentView();
    } catch {
      // Creation failures leave the composer and the source thread available for retry.
      if (currentView()) {
        setPending((current) => (current ? { ...current, failed: true, creationFailed: creating } : { markdown: "", activity: [], createdAt: new Date().toISOString(), failed: true }));
      }
      void loadThreads();
      if (creating) void loadProjects();
      return false;
    } finally {
      if (currentView()) sendingRef.current = false;
    }
  }, [data, loadThreads, loadProjects]);

  const running = ["preparing", "queued", "starting", "running", "waiting"].includes(detail?.status ?? "");
  useEffect(() => {
    if (!running || !selectedId || pending) return;
    let current = true;
    let reading = false;
    const refresh = async () => {
      if (reading) return;
      reading = true;
      try {
        const thread = await data.readChatThread(selectedId);
        if (current && selectedRef.current === selectedId) {
          setMessages(thread.messages); setActivity(thread.activity ?? []); setDetail(thread);
        }
      } finally { reading = false; }
    };
    const stop = pollWhileVisible(() => { void refresh().catch(() => {}); }, 1000, false);
    return () => { current = false; stop(); };
  }, [running, selectedId, pending, data]);

  return {
    threads, loadThreads, running,
    isCurrentView: (generation: number) => mounted.current && viewGeneration.current === generation,
    reloadThreads,
    viewGeneration: viewGeneration.current,
    selectedId,
    openThread,
    newChat,
    messages,
    activity,
    detail,
    projects,
    addProject: data.addProject ? addProject : undefined,
    target,
    /// Opens a new chat in this project (null: Scratch).
    newChatIn: (projectId: string | null) => { setTarget({ projectId, workspace: "folder" }); },
    setWorkspace: (workspace: "folder" | "worktree") => setTarget((current) => ({ ...current, workspace })),
    pending,
    send,
    stop: selectedId && data.stopChatRun ? () => data.stopChatRun!(selectedId) : undefined,
    /// One turn at a time; a failed turn still accepts a retry.
    busy: running || (pending !== null && !pending.failed),
  };
}

function upsert(rows: ChatActivity[], row: ChatActivity): ChatActivity[] {
  const index = rows.findIndex(({ id }) => id === row.id);
  if (index < 0) return [...rows, row];
  const next = rows.slice();
  next[index] = row;
  return next;
}
