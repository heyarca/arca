import { useEffect, useRef, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Composer } from "../components/Composer";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import { SwiftGlyph } from "../components/SwiftGlyph";
import type { ChatMessage, DesktopData } from "../data/contract";
import { useChat } from "../data/useChat";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import "../styles/swift-chat.css";

function greeting(hour: number) {
  return hour >= 5 && hour < 11 ? "goodMorning" : hour < 17 && hour >= 11 ? "goodAfternoon"
    : hour >= 17 && hour < 22 ? "goodEvening" : "goodNight";
}

type ThreadView = { id: string; title: string; messages: ChatMessage[] };

export function Chat({ data, onRecord }: { data: DesktopData; onRecord?: () => void }) {
  const { lang, t } = useLanguage();
  const chat = useChat(data);
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const searchInput = useRef<HTMLInputElement>(null);
  useEffect(() => { if (searching) searchInput.current?.focus(); }, [searching]);
  const stored = Array.isArray(chat.messages) ? chat.messages : [];
  const live: ChatMessage[] = chat.pending && !chat.pending.failed
    ? [...stored, { id: "pending-reply", role: "assistant", markdown: chat.pending.markdown, createdAt: chat.pending.createdAt }]
    : stored;
  const selected = chat.selectedId && Array.isArray(chat.threads) ? chat.threads.find(({ id }) => id === chat.selectedId) : undefined;
  const thread: ThreadView | undefined = chat.selectedId && live.length > 0
    ? { id: chat.selectedId, title: selected?.title || t("newChat"), messages: live }
    : undefined;
  const visible = Array.isArray(chat.threads)
    ? chat.threads.filter((item) => (item.title || t("newChat")).toLocaleLowerCase(lang).includes(query.trim().toLocaleLowerCase(lang)))
    : [];
  function newChat() { setQuery(""); chat.newChat(); }
  return (
    <div className="swift-chat" data-detail={Boolean(thread)}>
      <section className="chat-history" aria-label={t("recentChats")}>
        <header className="chat-list-header"><h1>{t("product")}</h1>
          <button type="button" className="icon-button" aria-label={t(searching ? "closeSearch" : "searchChats")} title={t(searching ? "closeSearch" : "searchChats")}
            onClick={() => { setSearching(!searching); setQuery(""); }}><Icon name={searching ? "close" : "search"} /></button>
        </header>
        {searching && <input ref={searchInput} type="search" className="chat-search" aria-label={t("searchChatsPlaceholder")} placeholder={t("searchChatsPlaceholder")} value={query} onChange={(e) => setQuery(e.target.value)} />}
        <button type="button" className="new-chat-row" onClick={newChat}><SwiftGlyph name="compose" />{t("newChat")}</button>
        <div className="chat-history-section"><h2>{t("projects")}</h2><button type="button" className="icon-button subtle" disabled aria-label={t("newProject")} title={t("desktopLocalUnavailable")}><Icon name="plus" /></button></div>
        {visible.length > 0 && <div className="chat-history-section"><h2>{t("recentChats")}</h2></div>}
        {chat.threads === null ? <p className="chat-list-note" role="status">{t("loading")}</p>
          : chat.threads === "error" ? <div className="chat-list-note" role="alert"><p>{t("loadError")}</p><button className="button" type="button" onClick={chat.reloadThreads}>{t("tryAgain")}</button></div>
            : visible.length === 0 ? <p className="chat-list-note">{t(query ? "noChatMatches" : "emptyChats")}</p>
              : <ul className="action-list chat-history-list">{visible.map(({ id, title }) => <li key={id}>
                <button type="button" className="list-button" aria-current={chat.selectedId === id || undefined} onClick={() => chat.openThread(id)}>
                  <Icon name="chat" /><span>{title || t("newChat")}</span>
                </button>
              </li>)}</ul>}
      </section>
      <section className="chat-canvas" aria-label={t("chat")}>
        <header className="chat-canvas-header">
          <div className="chat-header-leading">{thread && <button type="button" className="button detail-back" onClick={newChat}><Icon name="back" />{t("back")}</button>}</div>
          {thread && <div className="chat-header-identity"><ArcaPet size="avatar" /><span className="name-capsule">{t("product")}</span></div>}
          <div className="chat-header-tools">
            <button type="button" className="icon-button" disabled aria-label={t("browser")} title={t("desktopLocalUnavailable")}><Icon name="globe" /></button>
            {thread && <button type="button" className="button new-chat-header" onClick={newChat}>{t("newChat")}</button>}
            <button type="button" className="icon-button" disabled aria-label={t("needsYou")} title={t("desktopLocalUnavailable")}><SwiftGlyph name="inspector" /></button>
          </div>
        </header>
        {chat.messages === "error" ? <div className="chat-welcome" role="alert"><p>{t("loadError")}</p><button className="button" type="button" onClick={() => { if (chat.selectedId) void chat.openThread(chat.selectedId); }}>{t("tryAgain")}</button></div>
          : thread ? <article className="thread swift-chat-thread" aria-busy={Boolean(chat.pending)}><h2 className="visually-hidden">{thread.title}</h2>
          <ol className="thread-messages">{thread.messages.map((message, i) => {
            const previous = thread.messages[i - 1];
            const showTime = !previous || new Date(message.createdAt).getTime() - new Date(previous.createdAt).getTime() >= 30 * 60 * 1000
              || new Date(message.createdAt).toDateString() !== new Date(previous.createdAt).toDateString();
            const thinking = message.id === "pending-reply" && !message.markdown;
            return <li key={message.id} data-role={message.role}>
              {showTime && !thinking && <time className="chat-time" dateTime={message.createdAt}>{dateAndTime(message.createdAt, lang)}</time>}
              <div className="chat-bubble"><span className="visually-hidden">{t(message.role === "user" ? "me" : "product")}</span>
                {thinking ? <p className="chat-thinking">{t("chatThinking")}</p> : <MarkdownContent source={message.markdown} variant="chat" data={data} />}
              </div>
            </li>;
          })}</ol>
        </article> : <div className="chat-welcome">
          <button type="button" className="pet-record-button" aria-label={t("chatRecordHint")} title={t("chatRecordHint")} onClick={onRecord} disabled={!onRecord}>
            <span className="companion-glow" aria-hidden="true" /><ArcaPet size="hero" />
          </button>
          <div className="chat-greeting"><h1>{t(greeting(new Date().getHours()))}</h1><p>{t("chatWelcomeDetail")}</p></div>
          <div className="starter-prompts">{(["chatPromisePrompt", "chatCallsPrompt", "chatTomorrowPrompt"] as const).map((key) => <button type="button" key={key} onClick={() => { void chat.send(t(key)); }}>{t(key)}</button>)}</div>
        </div>}
        <div className="chat-composer-area">
          <Composer onSend={(text) => { void chat.send(text); }} disabled={chat.busy} />
          {chat.pending?.failed && <p className="chat-send-error" role="alert">{t("chatSendError")}</p>}
        </div>
      </section>
    </div>
  );
}
