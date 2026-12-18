import { useCallback, useEffect, useRef, useState } from "react";
import { appendMessage, markRead, reactTo, sortConversations } from "./connect";
import type { CardPayload, ConnectMessage, Conversation, Reaction } from "./connect";

// How Connect talks to other people's Arcas. There is no live channel yet (see desktop/dm-relay:
// the design and a tested Worker, not deployed), so `liveTransport()` returns null and Connect
// shows bundled samples. When the relay is live, only `liveTransport()` changes; the screen and
// useMessenger already work against this interface, and `memoryTransport` below drives them in tests.

export type Outgoing = { text?: string; card?: CardPayload };

export interface ConnectTransport {
  conversations(): Promise<Conversation[]>;
  /** Delivers one message; resolves with it as stored (server id and time, receipt "sent"). */
  send(conversationId: string, outgoing: Outgoing): Promise<ConnectMessage>;
  markRead(conversationId: string, at: string): Promise<void>;
  react(conversationId: string, messageId: string, reaction: Reaction | null): Promise<void>;
  /** Calls back when anything changed (a message arrived, a receipt moved, someone is typing). Returns the unsubscribe. */
  subscribe(onChange: () => void): () => void;
}

/** The authenticated Arca-to-Arca channel, or null while none is deployed. */
export function liveTransport(): ConnectTransport | null {
  return null;
}

/** An in-process transport: the same contract the relay will meet. Used by tests and the proof fixture. */
export function memoryTransport(initial: Conversation[], now: () => Date = () => new Date()): ConnectTransport & {
  /** Simulates their side: a message arrives (or a receipt/typing change) and subscribers are told. */
  arrive(conversationId: string, message: ConnectMessage): void;
  peek(): Conversation[];
} {
  let state = initial;
  let counter = 0;
  const listeners = new Set<() => void>();
  const emit = () => listeners.forEach((listener) => listener());
  const change = (id: string, fn: (conversation: Conversation) => Conversation) => {
    state = state.map((conversation) => conversation.id === id ? fn(conversation) : conversation);
    emit();
  };
  return {
    conversations: async () => structuredClone(state),
    send: async (id, outgoing) => {
      const message: ConnectMessage = { id: `sent-${++counter}`, from: "me", at: now().toISOString(), receipt: "sent", ...outgoing };
      change(id, (conversation) => appendMessage(conversation, message));
      return structuredClone(message);
    },
    markRead: async (id, at) => change(id, (conversation) => markRead(conversation, at)),
    react: async (id, messageId, reaction) => change(id, (conversation) => reactTo(conversation, messageId, reaction)),
    subscribe: (onChange) => { listeners.add(onChange); return () => { listeners.delete(onChange); }; },
    arrive: (id, message) => change(id, (conversation) => appendMessage(conversation, message)),
    peek: () => state,
  };
}

export type MessengerState = Conversation[] | "error" | null;

/** Conversations from a transport, newest first; selecting one reads it, sending is optimistic and never automatic. */
export function useMessenger(transport: ConnectTransport | null, now: () => Date = () => new Date()) {
  const [conversations, setConversations] = useState<MessengerState>(transport ? null : []);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [sendFailed, setSendFailed] = useState(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);

  const load = useCallback(async () => {
    if (!transport) { setConversations([]); return; }
    try {
      const next = sortConversations(await transport.conversations());
      if (mounted.current) setConversations(next);
    } catch {
      if (mounted.current) setConversations((current) => Array.isArray(current) ? current : "error");
    }
  }, [transport]);
  useEffect(() => {
    setConversations(transport ? null : []);
    void load();
    return transport?.subscribe(() => void load());
  }, [transport, load]);

  const select = useCallback((id: string | null) => {
    setSelectedId(id);
    if (!id || !transport) return;
    const at = now().toISOString();
    setConversations((current) => Array.isArray(current) ? current.map((conversation) => conversation.id === id ? markRead(conversation, at) : conversation) : current);
    void transport.markRead(id, at).catch(() => { /* the next refresh brings the real read state back */ });
  }, [transport, now]);

  const send = useCallback(async (id: string, outgoing: Outgoing) => {
    if (!transport) return false;
    setSendFailed(false);
    try { await transport.send(id, outgoing); await load(); return true; }
    catch { if (mounted.current) setSendFailed(true); return false; }
  }, [transport, load]);

  const react = useCallback(async (id: string, messageId: string, reaction: Reaction | null) => {
    if (!transport) return;
    setConversations((current) => Array.isArray(current) ? current.map((conversation) => conversation.id === id ? reactTo(conversation, messageId, reaction) : conversation) : current);
    try { await transport.react(id, messageId, reaction); } catch { await load(); }
  }, [transport, load]);

  return { conversations, selectedId, select, send, react, sendFailed, retry: load };
}
