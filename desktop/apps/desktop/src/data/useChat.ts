import { useCallback, useEffect, useRef, useState } from "react";
import type { ChatMessage, ChatThread, DesktopData } from "./contract";

export type ChatThreadList = ChatThread[] | "error" | null;
export type ChatThreadMessages = ChatMessage[] | "error" | null;

export type PendingReply = {
  markdown: string;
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
  const mounted = useRef(true);
  const selectedRef = useRef<string | null>(null);
  const sendingRef = useRef(false);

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

  const reloadThreads = useCallback(() => {
    setThreads(null);
    void loadThreads();
  }, [loadThreads]);

  const openThread = useCallback(async (id: string) => {
    selectedRef.current = id;
    setSelectedId(id);
    setMessages(null);
    setPending(null);
    sendingRef.current = false;
    try {
      const thread = await data.readChatThread(id);
      if (mounted.current && selectedRef.current === id) setMessages(thread.messages);
    } catch {
      if (mounted.current && selectedRef.current === id) setMessages("error");
    }
  }, [data]);

  const newChat = useCallback(() => {
    selectedRef.current = null;
    setSelectedId(null);
    setMessages(null);
    setPending(null);
    sendingRef.current = false;
  }, []);

  const send = useCallback(async (text: string) => {
    const trimmed = text.trim();
    if (!trimmed || sendingRef.current) return;
    sendingRef.current = true;
    setPending({ markdown: "", createdAt: new Date().toISOString(), failed: false });
    try {
      let open = selectedRef.current;
      if (!open) {
        const created = await data.createChatThread();
        open = created.id;
        selectedRef.current = open;
        if (mounted.current) setSelectedId(open);
      }
      const threadId = open;
      if (mounted.current) {
        setMessages((existing) => [...(Array.isArray(existing) ? existing : []), {
          id: `sending-${crypto.randomUUID()}`,
          role: "user",
          markdown: trimmed,
          createdAt: new Date().toISOString(),
        }]);
      }
      await data.sendChatMessage(threadId, trimmed, (delta) => {
        if (mounted.current) {
          setPending((current) => (current ? { ...current, markdown: current.markdown + delta } : current));
        }
      });
      // The stored thread is the truth once the reply is persisted.
      if (mounted.current && selectedRef.current === threadId) {
        const thread = await data.readChatThread(threadId);
        if (mounted.current && selectedRef.current === threadId) setMessages(thread.messages);
      }
      if (mounted.current) setPending(null);
      void loadThreads();
    } catch {
      // The user message is saved; only the reply failed.
      if (mounted.current) {
        setPending((current) => (current ? { ...current, failed: true } : { markdown: "", createdAt: new Date().toISOString(), failed: true }));
      }
      void loadThreads();
    } finally {
      sendingRef.current = false;
    }
  }, [data, loadThreads]);

  return {
    threads,
    reloadThreads,
    selectedId,
    openThread,
    newChat,
    messages,
    pending,
    send,
    /// One turn at a time; a failed turn still accepts a retry.
    busy: pending !== null && !pending.failed,
  };
}
