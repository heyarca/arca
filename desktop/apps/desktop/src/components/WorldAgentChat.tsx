import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import type { ChatMessage, DesktopData, WorldAgent } from "../data/contract";
import { modelShort, STATE_KEYS } from "../data/worldAgents";
import { pollWhileVisible } from "../data/visiblePolling";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { Icon } from "./Icon";

// The small chat window of one Arca on World's floor, next to it: its thread's last few messages, one
// line to send into that thread (the same daemon routes the chat screen uses), Open and Stop. Esc or a
// press outside the floor closes it; a press on empty floor does too (WorldFloor handles that one).

const WIDTH = 280;
const SHOWN = 3;

/** Markdown as one plain line: no code blocks, links read as their text, no marks. */
export function plain(markdown: string) {
  return markdown.replace(/```[\s\S]*?```/g, " ").replace(/!\[[^\]]*\]\([^)]*\)/g, " ").replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s{0,3}(#{1,6}|[-*+]|\d+\.|>)\s+/gm, "").replace(/[*_~`]+/g, "").replace(/\s+/g, " ").trim();
}

function elapsed(agent: WorldAgent, t: (key: StringKey) => string) {
  const from = Date.parse(agent.startedAt ?? "");
  if (agent.status !== "working" || Number.isNaN(from)) return null;
  const minutes = Math.max(0, Math.floor((Date.now() - from) / 60_000));
  if (minutes < 1) return t("worldJustNow");
  if (minutes < 60) return t("worldMinutes").replace("{count}", String(minutes));
  return t("worldHours").replace("{hours}", String(Math.floor(minutes / 60))).replace("{minutes}", String(minutes % 60));
}

export function AgentChat({ agent, data, anchor, root, layout, onOpen, onClose }: {
  agent: WorldAgent; data?: DesktopData;
  /** The Arca it belongs to, and the floor it is placed in. */
  anchor: RefObject<HTMLElement | null>; root: RefObject<HTMLElement | null>;
  /** Changes whenever the Arca moves on screen (pan, zoom, a new plan), so the window follows it. */
  layout: string;
  onOpen?: (id: string) => void; onClose: () => void;
}) {
  const { t } = useLanguage();
  const panel = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null);
  const [messages, setMessages] = useState<ChatMessage[] | "error" | null>(data ? null : []);
  const [outgoing, setOutgoing] = useState<ChatMessage | null>(null);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [failed, setFailed] = useState(false);
  const [stopping, setStopping] = useState(false);

  // Beside the Arca: to its right when there is room, else to its left, always inside the floor.
  const measure = useCallback(() => {
    const at = anchor.current?.getBoundingClientRect(), box = root.current?.getBoundingClientRect();
    if (!at || !box) return;
    const height = panel.current?.offsetHeight ?? 220;
    const right = at.right - box.left + 12;
    const left = right + WIDTH <= box.width - 12 ? right : Math.max(12, at.left - box.left - 12 - WIDTH);
    const top = Math.max(12, Math.min(at.top - box.top + at.height / 2 - height / 2, box.height - height - 12));
    setPlace((was) => (was && Math.abs(was.left - left) < 1 && Math.abs(was.top - top) < 1 ? was : { left, top }));
  }, [anchor, root]);
  useLayoutEffect(() => { measure(); }, [measure, layout, messages, outgoing]);
  useEffect(() => {
    const node = anchor.current;
    node?.addEventListener("transitionend", measure);
    window.addEventListener("resize", measure);
    return () => { node?.removeEventListener("transitionend", measure); window.removeEventListener("resize", measure); };
  }, [anchor, measure]);

  useEffect(() => { input.current?.focus({ preventScroll: true }); }, []);
  useEffect(() => {
    const key = (event: KeyboardEvent) => { if (event.key === "Escape" && !event.isComposing) { event.preventDefault(); onClose(); } };
    const press = (event: PointerEvent) => { if (!root.current?.contains(event.target as Node)) onClose(); };
    window.addEventListener("keydown", key);
    window.addEventListener("pointerdown", press);
    return () => { window.removeEventListener("keydown", key); window.removeEventListener("pointerdown", press); };
  }, [onClose, root]);

  const read = data?.readChatThread;
  const refresh = useCallback(() => {
    if (!read) return Promise.resolve();
    return Promise.resolve().then(() => read(agent.id)).then(
      (thread) => setMessages(thread.messages),
      () => setMessages((was) => (Array.isArray(was) ? was : "error")),
    );
  }, [read, agent.id]);
  useEffect(() => (read ? pollWhileVisible(() => void refresh(), 3000) : undefined), [read, refresh]);

  const send = async () => {
    const body = text.trim();
    if (!body || sending || !data) return;
    const id = crypto.randomUUID();
    setText(""); setFailed(false); setSending(true);
    setOutgoing({ id, role: "user", markdown: body, createdAt: new Date().toISOString() });
    try {
      if (agent.status === "working" && data.sendFollowUp) await data.sendFollowUp(agent.id, body, { type: "queue_after_active" }, undefined, undefined, id);
      // Done once the daemon has taken the message, not when the whole reply is in.
      else await new Promise<void>((resolve, reject) => { data.sendChatMessage(agent.id, body, () => {}, undefined, undefined, resolve, id).then(() => resolve(), reject); });
      await refresh();
    } catch {
      setFailed(true);
      setText((now) => now || body);
      setOutgoing(null);
    } finally {
      setSending(false);
    }
  };

  const stored = Array.isArray(messages) ? messages : [];
  const rows = [...stored, ...(outgoing && !stored.some((m) => m.id === outgoing.id) ? [outgoing] : [])]
    .map((m) => ({ ...m, line: plain(m.markdown) })).filter((m) => m.line).slice(-SHOWN);
  const time = elapsed(agent, t);
  const canStop = agent.status === "working" && data?.stopChatRun;
  const title = agent.title || t("worldUntitled");
  return <div ref={panel} className="agent-chat" role="dialog" aria-label={title} data-placed={place ? "" : undefined}
    style={place ? { left: place.left, top: place.top } : undefined}>
    <header className="agent-chat-head">
      <div className="agent-chat-title">
        <strong>{title}</strong>
        <span className="agent-chat-state" data-status={agent.status}><i />{[t(STATE_KEYS[agent.status]), time, modelShort(agent.model)].filter(Boolean).join(t("actionsUi.separator"))}</span>
      </div>
      <button type="button" className="icon-button subtle" aria-label={t("closeSheet")} onClick={onClose}><Icon name="close" /></button>
    </header>
    <ol className="agent-chat-log" aria-live="polite">
      {messages === null ? <li className="agent-chat-note">{t("loading")}</li>
        : rows.length === 0 ? <li className="agent-chat-note">{t("worldChatEmpty")}</li>
          : rows.map((m) => <li key={m.id} data-role={m.role} data-sending={m.id === outgoing?.id && !stored.some((s) => s.id === m.id) || undefined}>
            <span className="agent-chat-who">{t(m.role === "user" ? "me" : "product")}</span><p>{m.line}</p>
          </li>)}
    </ol>
    {failed && <p className="agent-chat-error" role="alert">{t("worldChatFailed")}</p>}
    {data && <form className="agent-chat-send" onSubmit={(event) => { event.preventDefault(); void send(); }}>
      <input ref={input} type="text" value={text} placeholder={t("worldChatPlaceholder")} aria-label={t("worldChatPlaceholder")} autoComplete="off"
        onChange={(event) => setText(event.currentTarget.value)} onKeyDown={(event) => { if (event.key === "Enter" && event.nativeEvent.isComposing) event.preventDefault(); }} />
      <button type="submit" className="agent-chat-go" aria-label={t("send")} disabled={!text.trim() || sending}><Icon name="arrow" /></button>
    </form>}
    <footer className="agent-chat-actions">
      {onOpen && <button type="button" className="agent-chat-open" onClick={() => onOpen(agent.id)}>{t("worldOpenThread")}</button>}
      {canStop && <button type="button" className="agent-chat-stop" disabled={stopping}
        onClick={() => { setStopping(true); void data!.stopChatRun!(agent.id).catch(() => {}).finally(() => setStopping(false)); }}><Icon name="stop" />{t("stopRun")}</button>}
    </footer>
  </div>;
}
