import { useEffect, useRef, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { Sample } from "../components/Sample";
import type { BrainPerson, ChatThread, DesktopData } from "../data/contract";
import { samples } from "../data/samples";
import type { useChat } from "../data/useChat";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import type { Translate } from "../strings/catalog";
import "../styles/insights.css";
import "../styles/connect.css";

// Connect: the people Arca knows from this Mac (meeting notes add them to the local brain, the
// cloud people list adds the rest) and Forward, which hands a chat to someone the way a messenger
// forwards a message. There is no Arca-to-Arca delivery yet, so Forward copies the chat as text
// or opens the macOS share menu (Messages, Mail, AirDrop); nothing pretends to send. News from
// connected people needs that delivery too, so it is a tagged sample; so are empty People and Forward.
type Person = { id: string; name: string; detail: string | null; openPromises: number };
const SHARE_LIMIT = 20_000;

export function Connect({ data, chat }: { data: DesktopData; chat: ReturnType<typeof useChat> }) {
  const { lang, t } = useLanguage();
  const [people, setPeople] = useState<Person[] | "error" | null>(null);
  const [forwarding, setForwarding] = useState<ChatThread | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let current = true;
    setPeople(null);
    // null marks a lookup that failed; empty lists stay a real "nobody yet".
    void Promise.all([
      data.brainPeople ? Promise.resolve().then(() => data.brainPeople!()).catch((error: unknown) => { console.warn("Arca connect: local people could not be read", error); return null; }) : [] as BrainPerson[],
      Promise.resolve().then(() => data.peoplePage(null, 0)).then((page) => page.people, () => null),
    ]).then(([foundLocal, foundCloud]) => {
      if (!current) return;
      // Nothing could be read: a retry, never sample people standing in for a failure.
      if (foundCloud === null && (foundLocal === null || !data.brainPeople)) { setPeople("error"); return; }
      const local = foundLocal ?? [];
      const cloud = foundCloud ?? [];
      const seen = new Set<string>();
      const rows: Person[] = [];
      for (const person of cloud) {
        seen.add(person.name.trim().toLowerCase());
        rows.push({ id: `cloud:${person.id}`, name: person.name, detail: [person.role, person.company].filter(Boolean).join(" · ") || null, openPromises: 0 });
      }
      for (const person of local) {
        if (seen.has(person.name.trim().toLowerCase())) continue;
        rows.push({ id: `brain:${person.id}`, name: person.name, detail: null, openPromises: person.openPromises });
      }
      setPeople(rows);
    });
    return () => { current = false; };
  }, [data, attempt]);
  const example = samples(lang);
  const threads = Array.isArray(chat.threads) ? [...chat.threads].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)).slice(0, 12) : null;
  return (
    <div className="insights connect">
      <header className="insights-header"><h1>{t("connect")}</h1></header>
      <div className="connect-body">
        <section className="insights-panel" aria-label={t("connectPeople")}>
          <h2>{t("connectPeople")}</h2>
          {people === null ? <p className="quest-note" role="status">{t("loading")}</p>
            : people === "error" ? <div className="quest-note" role="alert"><p>{t("connectPeopleError")}</p>
              <button type="button" className="button" onClick={() => setAttempt((n) => n + 1)}>{t("tryAgain")}</button></div>
            : people.length === 0 ? <Sample hint={t("connectSamplePeople")} label={t("connectPeople")}>
              <ul className="insights-rows">{example.contacts.map((person) => <li key={person.name}>
                <span className="insights-avatar" aria-hidden="true">{person.name.slice(0, 1)}</span>
                <span className="connect-person"><span className="insights-row-name">{person.name}</span>
                  <span className="insights-row-meta">{person.detail}</span></span>
                {person.promises > 0 && <span className="insights-row-meta">{t("connectOpenPromises").replace("{count}", String(person.promises))}</span>}
              </li>)}</ul>
            </Sample>
              : <ul className="insights-rows">{people.map((person) => <li key={person.id}>
                <span className="insights-avatar" aria-hidden="true">{person.name.slice(0, 1).toUpperCase()}</span>
                <span className="connect-person"><span className="insights-row-name">{person.name}</span>
                  {person.detail && <span className="insights-row-meta">{person.detail}</span>}</span>
                {person.openPromises > 0 && <span className="insights-row-meta">{t("connectOpenPromises").replace("{count}", String(person.openPromises))}</span>}
              </li>)}</ul>}
        </section>
        <section className="insights-panel" aria-label={t("connectNews")}>
          <h2>{t("connectNews")}</h2>
          <Sample hint={t("sampleArcasConnect")} label={t("connectNews")}>
            <ul className="connect-news">{example.contacts.map((person) => <li key={person.name}>
              <ArcaPet size="nav" />
              <span className="connect-thread-text"><span className="insights-row-name">{person.name}</span>
                <span className="insights-row-meta">{person.news}</span></span>
            </li>)}</ul>
          </Sample>
        </section>
        <section className="insights-panel" aria-label={t("connectForward")}>
          <h2>{t("connectForward")}</h2>
          <p className="connect-note">{t("connectForwardDetail")}</p>
          {threads === null ? <p className="quest-note" role="status">{t("loading")}</p>
            : threads.length === 0 ? <Sample hint={t("connectSampleThreads")} label={t("connectForward")}>
              <ul className="connect-threads">{example.threads.map((title) => <li key={title}>
                <span className="connect-thread-text"><span className="insights-row-name">{title}</span></span>
                <span className="connect-forward" aria-hidden="true"><Icon name="forward" /><span>{t("connectForwardAction")}</span></span>
              </li>)}</ul>
            </Sample>
              : <ul className="connect-threads">{threads.map((thread) => <li key={thread.id}>
                <span className="connect-thread-text"><span className="insights-row-name">{thread.title || t("newChat")}</span>
                  <span className="insights-row-meta">{dateAndTime(thread.updatedAt, lang)}</span></span>
                <button type="button" className="connect-forward" onClick={() => setForwarding(thread)} aria-label={`${t("connectForwardAction")}: ${thread.title || t("newChat")}`}>
                  <Icon name="forward" /><span>{t("connectForwardAction")}</span></button>
              </li>)}</ul>}
        </section>
      </div>
      {forwarding && <ForwardSheet data={data} thread={forwarding} onClose={() => setForwarding(null)} />}
    </div>
  );
}

/** The chat as Markdown a person can read anywhere: title, then each turn. */
export function forwardText(thread: ChatThread, t: Translate) {
  const lines = [`# ${thread.title || t("newChat")}`, ""];
  for (const message of thread.messages) {
    lines.push(`**${message.role === "user" ? t("me") : t("product")}:** ${message.markdown.trim()}`, "");
  }
  const text = lines.join("\n").trim() + `\n\n— ${t("connectForwardedFrom")}`;
  return text.length > SHARE_LIMIT ? text.slice(0, SHARE_LIMIT) + "…" : text;
}

function ForwardSheet({ data, thread, onClose }: { data: DesktopData; thread: ChatThread; onClose: () => void }) {
  const { t } = useLanguage();
  const dialog = useRef<HTMLDialogElement>(null);
  const [text, setText] = useState<string | null>(null);
  const [readFailed, setReadFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [status, setStatus] = useState<"copied" | "failed" | null>(null);
  useEffect(() => { dialog.current?.showModal(); }, []);
  useEffect(() => {
    let current = true;
    setReadFailed(false);
    setText(null);
    void Promise.resolve().then(() => data.readChatThread(thread.id)).then(
      (full) => { if (current) setText(forwardText(full, t)); },
      () => { if (current) setReadFailed(true); },
    );
    return () => { current = false; };
  }, [data, thread, t, attempt]);
  async function run(action: () => Promise<void>, done: "copied" | null) {
    try { await action(); setStatus(done); if (!done) onClose(); } catch { setStatus("failed"); }
  }
  return (
    <dialog ref={dialog} className="forward-sheet" aria-label={t("connectForward")} onClose={onClose}>
      <header className="forward-sheet-head">
        <h2>{t("connectForward")}</h2>
        <button type="button" className="icon-button subtle" onClick={onClose} aria-label={t("closeSheet")}><Icon name="close" /></button>
      </header>
      <div className="forward-preview" aria-live="polite">
        <span className="insights-row-name">{thread.title || t("newChat")}</span>
        {readFailed ? <><p>{t("loadError")}</p><button type="button" onClick={() => setAttempt(n => n + 1)}>{t("tryAgain")}</button></>
          : <p>{text === null ? t("loading") : text.split("\n").filter(Boolean).slice(1, 4).join(" ")}</p>}
      </div>
      <div className="forward-actions">
        <button type="button" className="forward-action" disabled={text === null} onClick={() => void run(() => data.copyMarkdownCode(text!), "copied")}>
          <Icon name="link" /><span>{t("connectCopy")}</span></button>
        {data.shareText && <button type="button" className="forward-action" disabled={text === null} onClick={() => void run(() => data.shareText!(text!), null)}>
          <Icon name="forward" /><span>{t("connectShareMac")}</span></button>}
      </div>
      {status && <p className={status === "failed" ? "chat-send-error" : "connect-note"} role={status === "failed" ? "alert" : "status"}>{t(status === "failed" ? "connectShareFailed" : "connectCopied")}</p>}
    </dialog>
  );
}
