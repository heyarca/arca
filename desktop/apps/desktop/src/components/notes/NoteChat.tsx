// Arca beside a note: a compact chat bound to the note. It runs on the ordinary chat client
// (data/useChat) in one scratch thread per note, and sends the note's current text with every
// question. An answer goes into the note only when the person presses Insert or Replace.
import { useEffect, useRef, useState } from "react";
import { ArcaPet } from "../ArcaPet";
import { Icon } from "../Icon";
import { MarkdownContent } from "../MarkdownContent";
import type { ChatMessage, DesktopData } from "../../data/contract";
import { noteTitle } from "../../data/myNotes";
import { useChat } from "../../data/useChat";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";

export type NoteChatAsk = { data: DesktopData; noteId: string; title: string };

const MARK = "\n\n---\nNote (context, do not repeat it back):\n<<<NOTE\n";
const NOTE_CHARS = 60_000;
const threadKey = (noteId: string) => `arcaNoteChat:${noteId}`;

/** The question as the person typed it, without the note that rides along. */
export function questionOf(markdown: string): string {
  const at = markdown.indexOf(MARK);
  return at >= 0 ? markdown.slice(0, at) : markdown;
}

/** The message sent: the question first, then the note (images dropped: they are data URLs). */
export function withNote(question: string, note: string, selection: string): string {
  const text = note.replace(/!\[[^\]]*\]\(data:[^)]*\)/g, "").slice(0, NOTE_CHARS);
  const picked = selection ? `\nSelected part:\n<<<SELECTION\n${selection.slice(0, 8000)}\nSELECTION>>>` : "";
  return `${question}${MARK}${text}\nNOTE>>>${picked}\nReply in markdown that can go straight into the note.`;
}

export function NoteChat({ open, onToggle, ask, read, selection, onInsert }: {
  open: boolean; onToggle(open: boolean): void; ask: NoteChatAsk;
  read(): string; selection(): string; onInsert(markdown: string, replace: boolean): void;
}) {
  const { t } = useLanguage();
  return <>
    <button type="button" className="note-chat-toggle" aria-expanded={open} aria-label={t(open ? "noteChatClose" : "noteChatOpen")}
      title={t(open ? "noteChatClose" : "noteChatOpen")} onClick={() => onToggle(!open)}>
      {open ? <Icon name="close" /> : <ArcaPet size="nav" />}
    </button>
    {open && <Panel ask={ask} read={read} selection={selection} onInsert={onInsert} />}
  </>;
}

function Panel({ ask, read, selection, onInsert }: { ask: NoteChatAsk; read(): string; selection(): string; onInsert(markdown: string, replace: boolean): void }) {
  const { t } = useLanguage();
  const chat = useChat(ask.data);
  const [draft, setDraft] = useState("");
  const [failed, setFailed] = useState(false);
  const [picked, setPicked] = useState(false);
  const list = useRef<HTMLDivElement>(null);
  const { openThread } = chat;
  useEffect(() => {
    let stored: string | null = null;
    try { stored = localStorage.getItem(threadKey(ask.noteId)); } catch { /* per-viewer only */ }
    if (stored) void openThread(stored);
  }, [ask.noteId, openThread]);
  useEffect(() => { const el = list.current; if (el) el.scrollTop = el.scrollHeight; }, [chat.messages, chat.pending?.markdown]);

  const send = async (question: string) => {
    const q = question.trim();
    if (!q || chat.busy) return;
    const part = selection();
    setPicked(Boolean(part));
    setFailed(false);
    setDraft("");
    const ok = await chat.send(withNote(q, read(), part), { title: `✦ ${noteTitle(read()) || ask.title || t("noteUntitled")}` }, undefined, {
      where: { projectId: null, workspace: "folder", threadId: chat.selectedId },
      onCreated: (id) => { try { localStorage.setItem(threadKey(ask.noteId), id); } catch { /* per-viewer only */ } },
    });
    if (!ok) setFailed(true);
  };
  const quick: [StringKey, string][] = [
    ["noteChatSummarize", t("noteChatSummarize")],
    ["noteChatContinue", t("noteChatContinue")],
    ["noteChatTodos", t("noteChatTodos")],
    ["noteChatRewrite", t("noteChatRewrite")],
  ];
  const messages: ChatMessage[] = Array.isArray(chat.messages) ? chat.messages : [];
  const streaming = chat.pending && !chat.pending.failed ? chat.pending.markdown : "";
  return <section className="note-chat" aria-label={t("noteChatTitle")}>
    <header className="note-chat-head"><ArcaPet size="nav" /><h2>{t("noteChatTitle")}</h2></header>
    <div className="note-chat-list" ref={list}>
      {messages.length === 0 && !streaming && <p className="note-chat-hint">{t("noteChatHint")}</p>}
      {messages.map((m) => m.role === "user"
        ? <p key={m.id} className="note-chat-q">{questionOf(m.markdown)}</p>
        : m.markdown.trim() && <div key={m.id} className="note-chat-a">
          <MarkdownContent source={m.markdown} variant="chat" data={ask.data} />
          <div className="note-chat-actions">
            <button type="button" onClick={() => onInsert(m.markdown, false)}>{t("noteChatInsert")}</button>
            {picked && <button type="button" onClick={() => onInsert(m.markdown, true)}>{t("noteChatReplace")}</button>}
          </div>
        </div>)}
      {chat.busy && <div className="note-chat-a" role="status">{streaming ? <MarkdownContent source={streaming} variant="chat" data={ask.data} />
        : <p className="note-chat-thinking">{t("noteChatThinking")}</p>}</div>}
      {failed && <p className="note-chat-error" role="alert">{t("noteChatFailed")}</p>}
    </div>
    <div className="note-chat-quick">{quick.map(([key, text]) => <button key={key} type="button" disabled={chat.busy}
      onMouseDown={(event) => event.preventDefault()} onClick={() => void send(text)}>{text}</button>)}</div>
    <form className="note-chat-form" onSubmit={(event) => { event.preventDefault(); void send(draft); }}>
      <input value={draft} onChange={(event) => setDraft(event.target.value)} placeholder={t("noteChatPlaceholder")} aria-label={t("noteChatPlaceholder")} />
      <button type="submit" disabled={!draft.trim() || chat.busy} aria-label={t("noteChatSend")}><Icon name="arrow" /></button>
    </form>
  </section>;
}
