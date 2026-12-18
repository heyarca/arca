import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArcaAvatar } from "../components/arcaWear";
import { ConversationList, PersonRows } from "../components/connect/ConversationList";
import type { ShareSources } from "../components/connect/ShareMenu";
import { Thread } from "../components/connect/Thread";
import { FaceAvatar, TrainerCard } from "../components/connect/TrainerCard";
import { WardrobePane } from "../components/connect/WardrobePane";
import { Icon } from "../components/Icon";
import { Sample } from "../components/Sample";
import { SearchField } from "../components/SearchField";
import { askArca } from "../data/arcaAssist";
import { assistPrompt, filterConversations, inviteText, messageText, peopleWithoutArca, sortConversations, totalUnread } from "../data/connect";
import type { CardPayload } from "../data/connect";
import { sampleConversations } from "../data/connectSamples";
import { liveTransport, memoryTransport, useMessenger } from "../data/connectTransport";
import type { ConnectTransport } from "../data/connectTransport";
import type { BrainPerson, ChatThread, DesktopData } from "../data/contract";
import type { HarnessData } from "../data/harness";
import { useTrainerStats } from "../data/trainerStats";
import { useSource } from "../data/useSource";
import type { useChat } from "../data/useChat";
import { useWardrobe } from "../data/wardrobe";
import { useCharacterId } from "../design/appearance";
import { useCopy } from "../strings/connectCopy";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import type { Translate } from "../strings/catalog";
import "../styles/connect.css";
import "../styles/connect-messenger.css";

// Connect: a messenger for Arcas. The left pane is conversations (each person's Arca is their
// avatar), the right pane is the thread, someone's trainer card, or my own card and wardrobe.
// There is no live Arca-to-Arca channel yet (desktop/dm-relay holds the design and a tested Worker,
// not deployed), so `liveTransport()` is null and the list shows a few bundled sample chats under
// one "Sample" tag. Everything on my side is real and local: the wardrobe, the trainer card, the
// people Arca knows from meetings (Invite only copies a text) and forwarding a chat as text.
// It opens without sign-in; nothing here sends anything.
type Person = { id: string; name: string; detail: string | null; openPromises: number };
const SHARE_LIMIT = 20_000;
const EXCERPT_LINES = 4;
const LINE_LIMIT = 140;

function usePeople(data: DesktopData) {
  const [people, setPeople] = useState<Person[] | "error" | null>(null);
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
      if (foundCloud === null && (foundLocal === null || !data.brainPeople)) { setPeople("error"); return; }
      const seen = new Set<string>();
      const rows: Person[] = [];
      for (const person of foundCloud ?? []) {
        seen.add(person.name.trim().toLowerCase());
        rows.push({ id: `cloud:${person.id}`, name: person.name, detail: [person.role, person.company].filter(Boolean).join(" · ") || null, openPromises: 0 });
      }
      for (const person of foundLocal ?? []) {
        if (seen.has(person.name.trim().toLowerCase())) continue;
        rows.push({ id: `brain:${person.id}`, name: person.name, detail: null, openPromises: person.openPromises });
      }
      setPeople(rows);
    });
    return () => { current = false; };
  }, [data, attempt]);
  return [people, () => setAttempt((n) => n + 1)] as const;
}

type Pane = { kind: "thread" } | { kind: "peer" } | { kind: "me" } | null;

export function Connect({ data, chat, harness, now: nowProp }: { data: DesktopData; chat: ReturnType<typeof useChat>; harness?: HarnessData; now?: Date }) {
  const { lang, t } = useLanguage();
  const copy = useCopy();
  const characterId = useCharacterId();
  const [wear] = useWardrobe();
  const stats = useTrainerStats(data, chat, harness);
  const skills = useSource(data.skillCatalog, "skill catalog");
  const now = useMemo(() => nowProp ?? new Date(), [nowProp]);
  const [people, retryPeople] = usePeople(data);

  // The live channel when one exists; otherwise bundled samples that behave like chats but deliver nothing.
  const live = useMemo<ConnectTransport | null>(() => liveTransport(), []);
  const sample = useMemo(() => live ? null : memoryTransport(sampleConversations(lang, now), () => now), [live, lang, now]);
  const messenger = useMessenger(live ?? sample, () => now);
  const readOnly = live === null;
  const conversations = Array.isArray(messenger.conversations) ? messenger.conversations : null;

  const [pane, setPane] = useState<Pane>(null);
  const [query, setQuery] = useState("");
  const [forwarding, setForwarding] = useState<"pick" | ChatThread | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [inviteFailed, setInviteFailed] = useState(false);
  const copiedTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(copiedTimer.current), []);

  const selected = conversations?.find((conversation) => conversation.id === messenger.selectedId) ?? null;
  const openConversation = (id: string) => { messenger.select(id); setPane({ kind: "thread" }); };
  const shown = conversations ? sortConversations(filterConversations(conversations, query)) : null;
  const invitable = Array.isArray(people) ? peopleWithoutArca(people, conversations ?? []) : [];
  const unread = conversations ? totalUnread(conversations) : 0;

  async function invite(person: { id: string; name: string }) {
    const text = inviteText(person.name, lang);
    try {
      if (data.copyMarkdownCode) await data.copyMarkdownCode(text); else await navigator.clipboard.writeText(text);
      setInviteFailed(false);
      setCopiedId(person.id);
      clearTimeout(copiedTimer.current);
      copiedTimer.current = setTimeout(() => setCopiedId(null), 2400);
    } catch { setInviteFailed(true); }
  }

  // What my Arca can attach as a card. Each source is read when its picker opens.
  const sources = useMemo<ShareSources>(() => ({
    notes: async () => {
      const meetings = data.localMeetings;
      if (!meetings) return [];
      const rows = meetings.recent ? await meetings.recent() : (await meetings.list()).meetings;
      return rows.filter((row) => row.phase === "complete" && row.title).slice(0, 12).map((row) => ({ id: row.id, title: row.title!, summary: row.tldr ?? "" }));
    },
    skills: async () => (await data.skillCatalog?.() ?? []).map((skill) => ({
      id: skill.id, name: lang === "ko" ? skill.nameKo : skill.nameEn, blurb: lang === "ko" ? skill.blurbKo : skill.blurbEn, prompt: lang === "ko" ? skill.tryPromptKo : skill.tryPromptEn,
    })),
    chats: async () => (Array.isArray(chat.threads) ? [...chat.threads].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)).slice(0, 12) : []).map((thread) => ({ id: thread.id, title: thread.title || t("newChat") })),
    excerpt: async (chatId, title): Promise<CardPayload | null> => {
      const full = await data.readChatThread(chatId);
      const lines = full.messages.filter((message) => message.markdown.trim()).slice(-EXCERPT_LINES)
        .map((message) => ({ who: message.role === "user" ? "me" as const : "arca" as const, text: message.markdown.trim().replace(/\s+/g, " ").slice(0, LINE_LIMIT) }));
      return lines.length ? { kind: "excerpt", title, lines } : null;
    },
  }), [data, chat.threads, lang, t]);

  const labels = useMemo(() => ({ note: copy("sharedNote"), promise: copy("sharedPromise"), skill: copy("sharedSkill"), excerpt: copy("sharedExcerpt"), file: copy("file") }), [copy]);
  const ask = useCallback((kind: "draft" | "summary") => {
    if (!selected) return Promise.reject(new Error("no conversation"));
    return askArca(data, assistPrompt(kind, selected, lang, (message) => messageText(message, labels)));
  }, [data, selected, lang, labels]);

  const send = useCallback((outgoing: { text?: string; card?: CardPayload }) => selected ? messenger.send(selected.id, outgoing) : Promise.resolve(false), [messenger, selected]);
  const react = useCallback((messageId: string, reaction: Parameters<typeof messenger.react>[2]) => { if (selected) void messenger.react(selected.id, messageId, reaction); }, [messenger, selected]);

  const showingPane = pane !== null && (pane.kind === "me" || selected !== null);
  const peerFace = selected ? { name: selected.peer.name, role: selected.peer.role ?? null, color: selected.peer.color, wear: selected.peer.wear, level: selected.peer.level,
    streak: selected.peer.streak, skills: selected.peer.skills, building: selected.peer.building, online: selected.peer.online } : null;

  const list = shown === null ? <p className="cm-note" role="status">{t("loading")}</p>
    : messenger.conversations === "error" ? <div className="cm-note" role="alert"><p>{t("loadError")}</p><button type="button" className="cm-pill" onClick={() => void messenger.retry()}>{t("tryAgain")}</button></div>
      : shown.length === 0 ? <p className="cm-note">{query ? copy("noMatches") : copy("noConversations")}</p>
        : <ConversationList conversations={shown} selectedId={pane?.kind === "me" ? null : messenger.selectedId} onSelect={openConversation} now={now} />;

  return (
    <div className="connect-messenger" data-showing={showingPane ? "pane" : "list"}>
      <h1 className="visually-hidden">{t("connect")}</h1>
      <aside className="cm-list" aria-label={copy("messages")}>
        <header className="cm-list-head">
          <button type="button" className="cm-me" onClick={() => setPane({ kind: "me" })} aria-current={pane?.kind === "me" ? "true" : undefined} aria-label={`${copy("myCard")}: ${copy("editCard")}`}>
            <ArcaAvatar wear={wear} colorId={characterId} px={42} live />
            <span className="cm-me-text"><span className="cm-me-name">{copy("me")}</span>
              <span className="cm-me-sub">{stats ? copy("levelShort", { level: stats.level }) : copy("myCard")}{stats && stats.streak > 0 ? ` · ${copy("streakDays", { count: stats.streak })}` : ""}</span></span>
            <Icon name="brush" />
          </button>
          <h2>{copy("messages")}{unread > 0 && <span className="cm-badge" role="img" aria-label={copy("unread", { count: unread })}>{unread}</span>}</h2>
          <SearchField value={query} onChange={(event) => setQuery(event.target.value)}
            placeholder={copy("searchPeople")} aria-label={copy("searchPeople")} />
        </header>
        <div className="cm-list-body">
          {readOnly ? <Sample open hint={copy("sampleHint")} label={copy("messages")}>{list}</Sample> : list}
          <section className="cm-people-block" aria-label={t("connectPeople")}>
            <h3>{copy("people")}</h3>
            {people === null ? <p className="cm-note" role="status">{t("loading")}</p>
              : people === "error" ? <div className="cm-note" role="alert"><p>{t("connectPeopleError")}</p><button type="button" className="cm-pill" onClick={retryPeople}>{t("tryAgain")}</button></div>
                : invitable.length === 0 ? null
                  : <><p className="cm-note">{copy("peopleHint")}</p>
                    <PersonRows people={invitable} onInvite={(person) => void invite(person)} copiedId={copiedId} />
                    <p className="cm-note cm-note--fine" role={inviteFailed ? "alert" : "status"}>{inviteFailed ? copy("inviteFailed") : copiedId ? copy("inviteCopied") : copy("inviteNote")}</p></>}
          </section>
          <section className="cm-forward-block" aria-label={t("connectForward")}>
            <button type="button" className="cm-pill" onClick={() => setForwarding("pick")}><Icon name="forward" /><span>{copy("forwardChat")}</span></button>
          </section>
        </div>
      </aside>
      <main className="cm-pane" aria-label={copy("messages")}>
        {pane?.kind === "me" ? <div className="cm-pane-scroll"><WardrobePane stats={stats} skills={skills ?? null} onBack={() => setPane(null)} /></div>
          : pane?.kind === "peer" && selected && peerFace ? <div className="cm-pane-scroll cm-pane-center">
            <button type="button" className="cm-pill cm-pane-back" onClick={() => setPane({ kind: "thread" })}><Icon name="back" /><span>{copy("back")}</span></button>
            <TrainerCard face={peerFace} onClose={() => setPane({ kind: "thread" })} /></div>
            : pane?.kind === "thread" && selected ? <Thread conversation={selected} readOnly={readOnly} now={now} sources={sources} onSend={send} onReact={react}
              onOpenCard={() => setPane({ kind: "peer" })} onBack={() => setPane(null)} ask={ask} sendFailed={messenger.sendFailed} />
              : <div className="cm-empty">
                <FaceAvatar face={{ wear, color: characterId }} px={120} />
                <h2>{copy(readOnly ? "unavailableTitle" : "pickConversation")}</h2>
                <p>{copy(readOnly ? "unavailableBody" : "pickConversationBody")}</p>
                <button type="button" className="cm-pill cm-pill--primary" onClick={() => setPane({ kind: "me" })}><Icon name="brush" /><span>{copy("editCard")}</span></button>
              </div>}
      </main>
      {forwarding === "pick" && <ForwardPicker chat={chat} onPick={setForwarding} onClose={() => setForwarding(null)} />}
      {forwarding && forwarding !== "pick" && <ForwardSheet data={data} thread={forwarding} onClose={() => setForwarding(null)} />}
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

function ForwardPicker({ chat, onPick, onClose }: { chat: ReturnType<typeof useChat>; onPick: (thread: ChatThread) => void; onClose: () => void }) {
  const { lang, t } = useLanguage();
  const copy = useCopy();
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { dialog.current?.showModal(); }, []);
  const threads = Array.isArray(chat.threads) ? [...chat.threads].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)).slice(0, 12) : null;
  return (
    <dialog ref={dialog} className="forward-sheet" aria-label={t("connectForward")} onClose={onClose}>
      <header className="forward-sheet-head">
        <h2>{copy("forwardPickTitle")}</h2>
        <button type="button" className="icon-button subtle" onClick={onClose} aria-label={t("closeSheet")}><Icon name="close" /></button>
      </header>
      <p className="connect-note">{t("connectForwardDetail")}</p>
      {threads === null ? <p className="quest-note" role="status">{t("loading")}</p>
        : threads.length === 0 ? <p className="quest-note">{copy("forwardEmpty")}</p>
          : <ul className="connect-threads">{threads.map((thread) => <li key={thread.id}>
            <span className="connect-thread-text"><span className="insights-row-name">{thread.title || t("newChat")}</span>
              <span className="insights-row-meta">{dateAndTime(thread.updatedAt, lang)}</span></span>
            <button type="button" className="connect-forward" onClick={() => onPick(thread)} aria-label={`${t("connectForwardAction")}: ${thread.title || t("newChat")}`}>
              <Icon name="forward" /><span>{t("connectForwardAction")}</span></button>
          </li>)}</ul>}
    </dialog>
  );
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
        {readFailed ? <><p>{t("loadError")}</p><div><button type="button" className="cm-pill" onClick={() => setAttempt(n => n + 1)}>{t("tryAgain")}</button></div></>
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
