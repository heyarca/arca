import { useEffect, useRef, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import { SwiftGlyph } from "../components/SwiftGlyph";
import type { ChatThread, DesktopData } from "../data/contract";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import "../styles/swift-chat.css";

function greeting(hour: number) {
  return hour >= 5 && hour < 11 ? "goodMorning" : hour < 17 && hour >= 11 ? "goodAfternoon"
    : hour >= 17 && hour < 22 ? "goodEvening" : "goodNight";
}

export function Chat({ data, onRecord }: { data: DesktopData; onRecord?: () => void }) {
  const { lang, t } = useLanguage();
  const [threads, setThreads] = useState<ChatThread[] | "error" | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [retry, setRetry] = useState(0);
  const searchInput = useRef<HTMLInputElement>(null);
  const selectedThread = threads !== "error" && threads?.find(({ id }) => id === selected);
  const thread = selectedThread && selectedThread.messages.length > 0 ? selectedThread : undefined;
  useEffect(() => {
    let current = true;
    void data.listChatThreads().then((value) => { if (current) setThreads(value); }, () => { if (current) setThreads("error"); });
    return () => { current = false; };
  }, [data, retry]);
  useEffect(() => { if (searching) searchInput.current?.focus(); }, [searching]);
  const visible = Array.isArray(threads) ? threads.filter((item) => item.title.toLocaleLowerCase(lang).includes(query.trim().toLocaleLowerCase(lang))) : [];
  function newChat() { setSelected(null); setQuery(""); }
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
        {threads === null ? <p className="chat-list-note" role="status">{t("loading")}</p>
          : threads === "error" ? <div className="chat-list-note" role="alert"><p>{t("loadError")}</p><button className="button" type="button" onClick={() => { setThreads(null); setRetry((value) => value + 1); }}>{t("tryAgain")}</button></div>
            : visible.length === 0 ? <p className="chat-list-note">{t(query ? "noChatMatches" : "emptyChats")}</p>
              : <ul className="action-list chat-history-list">{visible.map(({ id, title }) => <li key={id}>
                <button type="button" className="list-button" aria-current={selected === id || undefined} onClick={() => setSelected(id)}>
                  <Icon name="chat" /><span>{title}</span>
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
        {thread ? <article className="thread swift-chat-thread"><h2 className="visually-hidden">{thread.title}</h2>
          <ol className="thread-messages">{thread.messages.map((message, i) => {
            const previous = thread.messages[i - 1];
            const showTime = !previous || new Date(message.createdAt).getTime() - new Date(previous.createdAt).getTime() >= 30 * 60 * 1000
              || new Date(message.createdAt).toDateString() !== new Date(previous.createdAt).toDateString();
            return <li key={message.id} data-role={message.role}>
              {showTime && <time className="chat-time" dateTime={message.createdAt}>{dateAndTime(message.createdAt, lang)}</time>}
              <div className="chat-bubble"><span className="visually-hidden">{t(message.role === "user" ? "me" : "product")}</span><MarkdownContent source={message.markdown} variant="chat" data={data} /></div>
            </li>;
          })}</ol>
          <p className="read-only-note">{t("readOnlyChat")}</p>
        </article> : <div className="chat-welcome">
          <button type="button" className="pet-record-button" aria-label={t("chatRecordHint")} title={t("chatRecordHint")} onClick={onRecord} disabled={!onRecord}>
            <span className="companion-glow" aria-hidden="true" /><ArcaPet size="hero" />
          </button>
          <div className="chat-greeting"><h1>{t(greeting(new Date().getHours()))}</h1><p>{t("chatWelcomeDetail")}</p></div>
          <div className="starter-prompts">{(["chatPromisePrompt", "chatCallsPrompt", "chatTomorrowPrompt"] as const).map((key) => <button type="button" key={key} disabled title={t("chatSendUnavailable")}>{t(key)}</button>)}</div>
        </div>}
        <div className="chat-composer-area">
          <div className="composer chat-preview-composer" aria-describedby="chat-send-availability" title={t("chatSendUnavailable")}>
            <textarea aria-label={t("talkToArca")} placeholder={t("talkToArca")} rows={1} disabled />
            <button type="button" className="send-button" disabled aria-label={t("send")}><Icon name="arrow" /></button>
          </div>
          <p className="visually-hidden" id="chat-send-availability">{t("chatSendUnavailable")}</p>
        </div>
      </section>
    </div>
  );
}
