import { useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import { StatusPanel } from "../components/StatusPanel";
import type { ChatThread, DesktopData } from "../data/contract";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";

export function Chat({ data, openProfile }: { data: DesktopData; openProfile?: () => void }) {
  const { lang, t } = useLanguage();
  const [threads, setThreads] = useState<ChatThread[] | "error" | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const thread = threads !== "error" && threads?.find(({ id }) => id === selected);

  useEffect(() => {
    let current = true;
    void data.listChatThreads().then((value) => { if (current) setThreads(value); }, () => { if (current) setThreads("error"); });
    return () => { current = false; };
  }, [data]);

  return (
    <>
      <header className="pane-header"><h1>{t("chat")}</h1></header>
      {threads === null ? <p className="loading" role="status">{t("loading")}</p>
        : threads === "error" ? <StatusPanel title={t("loadError")} icon="chat" />
        : threads.length === 0 ? (
          <StatusPanel title={t("emptyChats")} detail={t("readOnlyChat")} icon="chat">
            {openProfile && <button type="button" className="button primary" onClick={openProfile}>{t("profile")}</button>}
          </StatusPanel>
        ) : (
          <div className="split-pane chat-split" data-detail={Boolean(thread)}>
            <section className="split-list">
              <div className="list-heading"><h2>{t("recentChats")}</h2></div>
              <ul className="action-list">
                {threads.map(({ id, title }) => (
                  <li key={id}><button type="button" className="list-button" aria-current={selected === id || undefined} onClick={() => setSelected(id)}>
                    <span>{title}</span><Icon name="chevron" />
                  </button></li>
                ))}
              </ul>
            </section>
            <section className="split-detail">
              {thread ? (
                <article className="thread">
                  <button type="button" className="button detail-back" onClick={() => setSelected(null)}><Icon name="back" />{t("back")}</button>
                  <h2>{thread.title}</h2>
                  <ol className="thread-messages">
                    {thread.messages.map((message) => (
                      <li key={message.id} data-role={message.role}>
                        <div className="message-heading">
                          <strong>{t(message.role === "user" ? "me" : "product")}</strong>
                          <time dateTime={message.createdAt}>{dateAndTime(message.createdAt, lang)}</time>
                        </div>
                        <MarkdownContent source={message.markdown} variant="chat" data={data} />
                      </li>
                    ))}
                  </ol>
                  <p className="muted">{t("readOnlyChat")}</p>
                </article>
              ) : <StatusPanel title={t("recentChats")} icon="chat" />}
            </section>
          </div>
        )}
    </>
  );
}
