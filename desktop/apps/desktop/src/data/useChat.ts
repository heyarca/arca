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
  const loadProjects = useCallback(async () => {
    if (!data.listProjects) return;
    // The engine starts on first use; a cold start can refuse the first read, so try a few times.
    for (let attempt = 0; attempt < 30; attempt++) {
      // A read sent while the engine is still starting can hang; give each try 8 seconds.
      const timeout = new Promise<never>((_, reject) => setTimeout(() => reject(new Error("timeout")), 8000));
      try { const value = await Promise.race([data.listProjects(), timeout]); if (mounted.current) setProjects(value); return; }
      catch { await new Promise((resolve) => setTimeout(resolve, 1000)); }
    }
  }, [data]);
  useEffect(() => { void loadProjects(); }, [loadProjects]);
  // Threads reload after every turn and owner change; the project list follows.
  useEffect(() => { if (Array.isArray(threads)) void loadProjects(); }, [threads, loadProjects]);
  const addProject = useCallback(async () => {
    const added = await data.addProject?.();
    if (!added) return null;
    await loadProjects();
    if (mounted.current) setTarget({ projectId: added.id, workspace: "folder" });
    return added;
  }, [data, loadProjects]);

  const reloadThreads = useCallback(() => {
    setThreads(null);
    void loadThreads();
  }, [loadThreads]);

  const openThread = useCallback(async (id: string) => {
    viewGeneration.current++;
    selectedRef.current = id;
    setSelectedId(id);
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

  const send = useCallback(async (text: string, selection?: ChatSelection, onDelta?: (delta: string) => void) => {
    const trimmed = text.trim();
    if (!trimmed || sendingRef.current) return false;
    const generation = viewGeneration.current;
    const currentView = () => mounted.current && viewGeneration.current === generation;
    sendingRef.current = true;
    setPending({ markdown: "", activity: [], createdAt: new Date().toISOString(), failed: false });
    try {
      let open = selectedRef.current;
      if (!open) {
        const where = targetRef.current.projectId ? { projectId: targetRef.current.projectId, workspace: targetRef.current.workspace } : {};
        const created = await data.createChatThread({ title: trimmed, ...selection, ...where });
        if (!currentView()) { void loadThreads(); return false; }
        open = created.id;
        selectedRef.current = open;
        if (mounted.current) setSelectedId(open);
      }
      const threadId = open;
      if (currentView()) {
        setMessages((existing) => [...(Array.isArray(existing) ? existing : []), {
          id: `sending-${crypto.randomUUID()}`,
          role: "user",
          markdown: trimmed,
          createdAt: new Date().toISOString(),
        }]);
      }
      await data.sendChatMessage(threadId, trimmed, (delta) => {
        if (currentView()) {
          onDelta?.(delta);
          setPending((current) => (current ? { ...current, markdown: current.markdown + delta } : current));
        }
      }, selection, (row) => {
        if (currentView()) {
          setPending((current) => current ? { ...current, activity: upsert(current.activity, row) } : current);
        }
      });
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
      return currentView();
    } catch {
      // The user message is saved; only the reply failed.
      if (currentView()) {
        setPending((current) => (current ? { ...current, failed: true } : { markdown: "", activity: [], createdAt: new Date().toISOString(), failed: true }));
      }
      void loadThreads();
      return false;
    } finally {
      if (currentView()) sendingRef.current = false;
    }
  }, [data, loadThreads]);

  return {
    threads,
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
    busy: pending !== null && !pending.failed,
  };
}

function upsert(rows: ChatActivity[], row: ChatActivity): ChatActivity[] {
  const index = rows.findIndex(({ id }) => id === row.id);
  if (index < 0) return [...rows, row];
  const next = rows.slice();
  next[index] = row;
  return next;
}
