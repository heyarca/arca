import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { PhoneOffer } from "./components/PhoneOffer";
import { AccountSheet } from "./components/AccountSheet";
import { ArcaPet } from "./components/ArcaPet";
import { CommandPalette } from "./components/CommandPalette";
import { Icon } from "./components/Icon";
import { QuestPanel } from "./components/QuestPanel";
import { RecordControl } from "./components/RecordControl";
import { ScribeOptions } from "./components/ScribeOptions";
import { SwiftGlyph } from "./components/SwiftGlyph";
import { useSidebarResize } from "./components/SidebarResize";
import { ThreadList, threadOrder } from "./components/ThreadList";
import { AppearanceProvider, useAppearance } from "./design/appearance";
import { characterHue, DEFAULT_CHARACTER_ID } from "./design/characterColor";
import { CommandRegistryContext, extraCommands, imeActive, isPaletteShortcut, neighbourThread, shellCommands, threadEntries } from "./data/commandPalette";
import type { CommandRegistry, Destination, PaletteCommand, PaletteThread } from "./data/commandPalette";
import { desktopData } from "./data/contract";
import type { AccountIdentity, CloudProfile, DesktopData } from "./data/contract";
import { MeetingHandoffContext } from "./data/meetingHandoff";
import { CALENDAR_RECEIPT_EVENT, emptyDraft, type CalendarDraftRequest } from "./data/calendarEvents";
import { CalendarEventDraft } from "./components/CalendarEventDraft";
import { OwnerGenerationContext } from "./data/ownerGeneration";
import { useRecording } from "./data/recording";
import type { RecordingController, RecordingData, RecordingStatus } from "./data/recording";
import { PLACES, readSpot, saveSpot } from "./data/places";
import type { Place } from "./data/places";
import { setSidebarPrefs, useSidebarPrefs } from "./data/sidebarPrefs";
import { queueNewChatFiles } from "./data/sidebarDrafts";
import { isListed, isSettled, isSnoozed, needsAttention, threadStatus } from "./data/threadStatus";
import { useChat } from "./data/useChat";
import { requestSettingsSection, SETTINGS_SECTION_EVENT } from "./data/settingsNav";
import type { RecordingTranscription } from "./data/localMeetings";
import { keyOf, resolveChoice, useLoadShortcuts } from "./data/shortcuts";
import { useCloudProfile } from "./data/useCloudProfile";
import { useRelay } from "./data/useRelay";
import { useSignIn } from "./data/useSignIn";
import { ChatCanvas } from "./screens/Chat";
import { isMainThread } from "./data/threadSections";
import { useNotchTalk } from "./components/talk/useNotchTalk";
import { LanguageProvider, useLanguage } from "./strings/language";
import arcaLockupDark from "./assets/brand/Arca-dark.svg?no-inline";
import arcaLockupLight from "./assets/brand/Arca-light.svg?no-inline";
import "./styles/swift-shell.css";

// The chat canvas loads with the shell, since the agent can speak at any time; the other screens load on first visit.
const Library = lazy(() => import("./screens/Library").then((m) => ({ default: m.Library })));
const World = lazy(() => import("./screens/World").then((m) => ({ default: m.World })));

export function App({ data = desktopData, recording }: {
  data?: DesktopData; recording?: RecordingData;
}) {
  return <LanguageProvider><AppearanceProvider><Shell data={data} recording={recording} /></AppearanceProvider></LanguageProvider>;
}

/** `skillProjectId`: only when `/agent-skills` opened Settings, the chat's project to preview. */
type Sheet = { section: "profile" | "settings"; entry: number; skillProjectId?: string } | null;
/** What the agent opens with: an unsent draft, files for its composer, or the chat the person was in before a launch or a sign-in. */
type AgentRequest = { text?: string; files?: File[]; thread?: string | null };
/** What the Notetaker opens on: a recording, or on its Wiki side a promise or a note. */
type NotetakerView = { focus?: string; promiseId?: string; noteId?: string };

function Shell({ data, recording }: { data: DesktopData; recording?: RecordingData }) {
  // Launch: back where the person left off; the first launch opens the Notetaker.
  const [spot] = useState(readSpot);
  const [place, setPlace] = useState<Place>(spot.place);
  // `entry` opens the Notetaker afresh for each request; `wiki` follows its Recordings | Wiki toggle.
  const [notetaker, setNotetaker] = useState<NotetakerView & { entry: number }>({ entry: 0 });
  const [wiki, setWiki] = useState(spot.wiki);
  // ⌘I: a count the Wiki takes once to open a new blank note (0: none pending).
  const [newNote, setNewNote] = useState(0);
  const takeNewNote = useCallback(() => setNewNote(0), []);
  const [sheet, setSheet] = useState<Sheet>(null);
  const [palette, setPalette] = useState(false);
  const [registry] = useState<CommandRegistry>(() => new Map());
  const [recordRequested, setRecordRequested] = useState(false);
  const [draft, setDraft] = useState("");
  const consumeDraft = useCallback(() => setDraft(""), []);
  // The thread list says which chat is the main one, so what is meant for the agent waits here until it has loaded.
  const [waiting, setWaiting] = useState<AgentRequest | null>(() => spot.place === "agent" ? { thread: spot.thread } : null);
  const { t } = useLanguage();
  const sidebarLayout = useSidebarResize();
  const signIn = useSignIn(data);
  const capture = useRecording(recording, signIn.ownerGeneration);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  const { profile: cloudProfile, reload: reloadCloudProfile } = useCloudProfile(data, identity);
  const chat = useChat(data, place === "agent");
  const owner = identity ? `${identity.organizationId}:${identity.userId}` : "local";
  const sidebarPrefs = useSidebarPrefs();
  const threadList = Array.isArray(chat.threads) ? chat.threads : null;
  const mainThread = useMemo(() => threadList ? threadList.find((thread) => thread.id === sidebarPrefs.mainThread && thread.archived !== true)
    ?? threadList.find((thread) => thread.archived !== true && isMainThread(thread)) : undefined, [threadList, sidebarPrefs.mainThread]);
  // The notch shows the main chat and talks to it.
  useNotchTalk(data, mainThread);
  const accountName = cloudProfile?.displayName.trim() || identity?.name?.trim() || null;
  // A new owner reads its own threads; the first render already loads them.
  const ownerGeneration = useRef(signIn.ownerGeneration);
  const { newChat, reloadThreads, selectedId } = chat;
  useEffect(() => {
    if (ownerGeneration.current === signIn.ownerGeneration) return;
    ownerGeneration.current = signIn.ownerGeneration;
    newChat();
    reloadThreads();
    if (place === "agent") setWaiting((request) => request ?? { thread: selectedId });
  }, [signIn.ownerGeneration, newChat, reloadThreads, place, selectedId]);
  const openProfile = useCallback(() => setSheet((current) => ({ section: "profile", entry: (current?.entry ?? 0) + 1 })), []);
  const openSettings = useCallback(() => setSheet((current) => ({ section: "settings", entry: (current?.entry ?? 0) + 1 })), []);
  // Settings imported sessions: the sidebar reads the engine's threads and projects again.
  useEffect(() => { window.addEventListener("arca:threads-changed", reloadThreads); return () => window.removeEventListener("arca:threads-changed", reloadThreads); }, [reloadThreads]);
  useEffect(() => { window.addEventListener("arca:provider-settings", openSettings); return () => window.removeEventListener("arca:provider-settings", openSettings); }, [openSettings]);
  const openNotetaker = useCallback((view: NotetakerView = {}, side: "recordings" | "wiki" = "recordings") => {
    setNotetaker(({ entry }) => ({ entry: entry + 1, ...view }));
    setWiki(side === "wiki");
    setPlace("notetaker");
    setSheet(null);
    setWaiting(null);
  }, []);
  // Recordings already on view stay as they are, with the meeting that is open.
  const onRecordings = useRef(false);
  onRecordings.current = place === "notetaker" && !wiki;
  const openRecording = useCallback((id: string | null) => {
    if (id) openNotetaker({ focus: id }); else if (onRecordings.current) setSheet(null); else openNotetaker();
  }, [openNotetaker]);
  // `/agent-skills` opens Settings on Agent Skills for the chat's project. The project rides on
  // this one sheet, so Settings opened any other way starts with no project chosen.
  const openAgentSkills = useCallback((projectId: string | undefined) => {
    requestSettingsSection("skills");
    setSheet((current) => ({ section: "settings", entry: (current?.entry ?? 0) + 1, skillProjectId: projectId }));
  }, []);
  const openPromise = useCallback((id: string) => openNotetaker({ promiseId: id }, "wiki"), [openNotetaker]);
  // A memoized chat row receives this; it must keep one identity while replies stream.
  const openNote = useCallback((id: string) => openNotetaker({ noteId: id }, "wiki"), [openNotetaker]);
  const startNote = useCallback(() => {
    if (!data.myNotes) return;
    if (place === "notetaker") setSheet(null); else openNotetaker({}, "wiki");
    setNewNote((n) => n + 1);
  }, [data.myNotes, place, openNotetaker]);
  // ⌘[ and ⌘] walk the chats visited, like a browser (T3 navigation.back / forward).
  const visited = useRef<{ stack: (string | null)[]; at: number; replaying: boolean }>({ stack: [], at: -1, replaying: false });
  const showChat = useCallback((id: string | null) => {
    const trail = visited.current;
    if (!trail.replaying && trail.stack[trail.at] !== id) {
      trail.stack = [...trail.stack.slice(0, trail.at + 1), id].slice(-50);
      trail.at = trail.stack.length - 1;
    }
    setDraft("");
    setWaiting(null);
    setPlace("agent");
    setSheet(null);
  }, []);
  const openChat = useCallback((id: string | null) => {
    showChat(id);
    if (id) void chat.openThread(id); else chat.newChat();
  }, [chat, showChat]);
  /** The agent is one conversation: this opens the main chat, or before there is one, the composer that starts it. */
  const openAgent = useCallback((request: AgentRequest = {}) => {
    // A main chat this window just made may not be on the list yet.
    const id = threadList?.find((thread) => thread.id === request.thread && thread.archived !== true)?.id
      ?? mainThread?.id ?? (chat.selectedId === sidebarPrefs.mainThread ? chat.selectedId : null);
    if (!id && !threadList) {
      if (chat.selectedId) chat.newChat();
      setPlace("agent");
      setSheet(null);
      setWaiting(request);
      return;
    }
    showChat(id);
    if (!id) chat.startMain();
    // Already the open chat: read it again, but keep a reply that is still streaming.
    else if (chat.selectedId === id && chat.messages !== "error") void chat.refresh(id).catch(() => undefined);
    else void chat.openThread(id);
    if (request.text) setDraft(request.text);
    if (request.files?.length) { if (id) chat.attachFiles?.(id, request.files); else queueNewChatFiles(request.files); }
  }, [threadList, mainThread, sidebarPrefs.mainThread, chat, showChat]);
  useEffect(() => {
    if (!waiting || !threadList) return;
    if (!chat.selectedId || waiting.text || waiting.files) { openAgent(waiting); return; }
    // A first message sent before the list had loaded: its chat stays open, and is the main chat if there was none.
    if (!mainThread) setSidebarPrefs({ mainThread: chat.selectedId });
    setWaiting(null);
  }, [waiting, threadList, openAgent, mainThread, chat.selectedId]);
  const goTo = useCallback((to: Destination) => {
    if (to === "agent") openAgent();
    else if (to === "wiki") openNotetaker({}, "wiki");
    else if (to === "notetaker") openRecording(null);
    else { setPlace(to); setSheet(null); setWaiting(null); }
  }, [openAgent, openNotetaker, openRecording]);
  // Briefing "Ask about this": an ordinary new chat with the quoted brief in the composer.
  const askAbout = useCallback((text: string) => { openChat(null); setDraft(text); }, [openChat]);
  const openThreadFromAlert = chat.openThread;
  useEffect(() => data.chatAlerts?.onOpen(id => {
    setSheet(null);
    setPlace("agent");
    setDraft("");
    setWaiting(null);
    void openThreadFromAlert(id);
  }), [data, openThreadFromAlert]);
  // Arca in the notch: a meeting row opens in the Notetaker; dropped files, and a to-do that no chat stands behind, go to the agent.
  const notch = data.system?.notch;
  useEffect(() => notch?.onOpenMeeting(openRecording), [notch, openRecording]);
  // A finished or failed background recording raises a native alert; its click opens the same item.
  useEffect(() => data.chatAlerts?.onOpenMeeting?.(openRecording), [data.chatAlerts, openRecording]);
  // The notch draws the same Arca in the same saved color.
  const { characterId } = useAppearance();
  useEffect(() => { notch?.setCharacter?.(characterId === DEFAULT_CHARACTER_ID ? null : characterHue(characterId)); }, [notch, characterId]);
  useEffect(() => notch?.onAttach(files => openAgent({ files: files.map(file => new File([file.bytes], file.name)) })), [notch, openAgent]);
  useEffect(() => notch?.onOpenActions?.(() => openAgent()), [notch, openAgent]);
  // "Ask about a screen": the shell captured first and only then came forward;
  // the picture waits in a new chat draft until Send.
  const screenAsk = data.screenAsk;
  useEffect(() => screenAsk?.onCaptured(capture => {
    openChat(null);
    queueNewChatFiles([new File([capture.bytes], capture.name, { type: "image/png" })]);
  }), [screenAsk, openChat]);
  const openSettingsSection = useCallback((id: string) => {
    requestSettingsSection(id);
    setSheet(current => ({ section: "settings", entry: (current?.entry ?? 0) + 1 }));
  }, []);
  useEffect(() => screenAsk?.onUnavailable(() => openSettingsSection("screenAsk")), [screenAsk, openSettingsSection]);
  useEffect(() => {
    const open = (event: Event) => {
      if ((event as CustomEvent<string>).detail === "autoYes" && !sheet) openSettings();
    };
    window.addEventListener(SETTINGS_SECTION_EVENT, open);
    return () => window.removeEventListener(SETTINGS_SECTION_EVENT, open);
  }, [openSettings, sheet]);
  const startRecording = async (transcription?: RecordingTranscription) => {
    if (!identity && !data.localMeetings) { openProfile(); return; }
    setRecordRequested(true);
    if (["idle", "finished", "failed"].includes(capture.state.phase)) {
      if (data.localMeetings) {
        if (!(await capture.start(transcription))) return;
      } else {
        void capture.start();
      }
    }
    openRecording(null);
  };
  useEffect(() => { if (!waiting) saveSpot({ place, wiki, thread: chat.selectedId }); }, [waiting, place, wiki, chat.selectedId]);
  // Arca can speak first: the Agent entry shows what is new in the main chat until the person is looking at it.
  const mainOpen = place === "agent" && chat.selectedId === (mainThread?.id ?? null);
  const news = mainThread && !mainOpen && needsAttention(mainThread) ? threadStatus(mainThread) : null;
  const order = threadOrder(chat.threads, chat.projects.map(({ id }) => id), { only: sidebarPrefs.onlyProject });
  const { setChoice: setTheme } = useAppearance();
  const goVisited = useCallback((step: -1 | 1) => {
    const trail = visited.current;
    const to = trail.at + step;
    if (to < 0 || to >= trail.stack.length) return;
    trail.at = to;
    trail.replaying = true;
    try { openChat(trail.stack[to] ?? null); } finally { trail.replaying = false; }
  }, [openChat]);
  const openScratch = useCallback(() => { chat.newChatIn(null); openChat(null); }, [chat, openChat]);
  // The Dock badge counts the chats that need the person: approvals, questions, failures and unread results.
  const { chatAlerts } = data;
  const attention = Array.isArray(chat.threads) ? chat.threads.filter((thread) => isListed(thread) && !thread.archived && !isSettled(thread) && !isSnoozed(thread) && needsAttention(thread)).length : 0;
  useEffect(() => { void chatAlerts?.setAttention?.(attention).catch(() => undefined); }, [chatAlerts, attention]);
  // F6 moves between the sidebar and the workspace (⇧F6 back).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "F6" || event.metaKey || event.ctrlKey || event.altKey) return;
      const areas = [...document.querySelectorAll<HTMLElement>(".sidebar, .workspace")].filter((area) => area.offsetParent !== null || area.getClientRects().length > 0);
      if (areas.length < 2) return;
      event.preventDefault();
      const at = areas.findIndex((area) => area.contains(document.activeElement));
      const next = areas[(at + (event.shiftKey ? areas.length - 1 : 1)) % areas.length]!;
      const field = next.matches(".workspace") ? next.querySelector<HTMLElement>("textarea, [contenteditable=true]") : null;
      (field ?? next.querySelector<HTMLElement>("[aria-current], [data-nav], button, [tabindex]") ?? next).focus();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  useLoadShortcuts(data.admin);
  useEffect(() => {
    function shortcut(event: KeyboardEvent) {
      // Shortcuts the person changed in Settings (the table in data/shortcuts.ts); defaults fall through below.
      const choice = resolveChoice(event);
      if (choice) {
        if (choice === "displaced" || event.repeat || imeActive(event)) return;
        const run: Record<string, (() => void) | undefined> = {
          "commandPalette.toggle": () => setPalette((open) => !open),
          "chat.new": () => openChat(null),
          "note.new": () => startNote(),
          "settings.open": openSettings,
          "usage.open": () => { requestSettingsSection("usage"); openSettings(); },
          "thread.previous": () => { const target = neighbourThread(order, chat.selectedId, -1); if (target !== undefined) openChat(target); },
          "thread.next": () => { const target = neighbourThread(order, chat.selectedId, 1); if (target !== undefined) openChat(target); },
        };
        const action = run[choice.command];
        if (action && (!palette || choice.command === "commandPalette.toggle")) { event.preventDefault(); event.stopImmediatePropagation(); action(); }
        return;
      }
      if (!event.metaKey || event.repeat || imeActive(event)) return;
      // ⌥⌘N: a new chat without a project (T3 chat.newLocal).
      if (event.altKey) {
        if (!palette && !event.shiftKey && (event.code === "KeyN" || event.key.toLowerCase() === "n")) { event.preventDefault(); openScratch(); }
        return;
      }
      // ⌘K toggles the palette; a Korean IME mid-composition keeps its keys. While it is open nothing else fires behind it.
      if (isPaletteShortcut(event)) { if (!event.isComposing && event.keyCode !== 229) { event.preventDefault(); setPalette((open) => !open); } return; }
      if (palette) return;
      if (event.key === ",") { event.preventDefault(); openSettings(); return; }
      if (event.key.toLowerCase() === "u" && !event.shiftKey && data.admin) { event.preventDefault(); requestSettingsSection("usage"); openSettings(); return; }
      if (event.key === "[" && sheet?.section === "settings") { event.preventDefault(); openProfile(); return; }
      // ⇧⌘[ / ⇧⌘] step through the thread list (T3's thread.previous / thread.next); `code` because Shift changes `key`.
      if (event.shiftKey && (event.code === "BracketLeft" || event.code === "BracketRight")) {
        const target = imeActive(event) ? undefined : neighbourThread(order, chat.selectedId, event.code === "BracketLeft" ? -1 : 1);
        if (target === undefined) return;
        event.preventDefault();
        openChat(target);
        return;
      }
      if (!event.shiftKey && (event.key === "[" || event.key === "]")) { event.preventDefault(); goVisited(event.key === "[" ? -1 : 1); return; }
      if (!event.shiftKey && event.key.toLowerCase() === "b" && !(event.ctrlKey && (event.target as HTMLElement | null)?.closest(".terminal-panel, .xterm"))) {
        event.preventDefault(); sidebarLayout.toggleHidden(); return;
      }
      if (event.shiftKey) return;
      // ⌘I is a new note in the Wiki, from anywhere in the app.
      if (keyOf(event) === "i" && !event.ctrlKey) { event.preventDefault(); startNote(); return; }
      // ⌘N is a new chat (T3 Code); recording moved to ⇧⌘N (RecordControl).
      if (event.key.toLowerCase() === "n") { event.preventDefault(); openChat(null); return; }
      // ⌘1…⌘9 open the Nth row of the thread list, main control first.
      if (/^[1-9]$/.test(event.key)) {
        const target = order[Number(event.key) - 1];
        if (target === undefined) return;
        event.preventDefault();
        openChat(target);
      }
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [openSettings, openProfile, openChat, openScratch, goVisited, sidebarLayout, sheet, order, palette, chat.selectedId, data.admin, startNote]);
  const closePalette = useCallback(() => setPalette(false), []);
  const here = mainOpen ? "agent" : place === "agent" ? null : place === "notetaker" && wiki ? "wiki" : place;
  const runPalette = useCallback((row: PaletteCommand | PaletteThread) => { setPalette(false); row.run(); }, []);
  const workspace: WorkspaceProps = {
    data, signIn, place, chat, owner, cloudProfile, reloadCloudProfile, openProfile, sheet, closeSheet: () => setSheet(null),
    onRecord: () => void startRecording(), startWithOptions: startRecording, recordingState: capture.state, recordingControl: capture,
    notetaker, wiki, onWiki: setWiki, onOpenWiki: () => openNotetaker({}, "wiki"), onOpenRecording: openRecording, onOpenPromise: openPromise, onOpenNote: openNote,
    newNote, onNewNoteTaken: takeNewNote, onOpenChat: openChat, draft, onDraftUsed: consumeDraft, onAskAbout: askAbout, onAskAgent: openAgent, onAgentSkills: openAgentSkills,
  };
  return (
    <OwnerGenerationContext.Provider value={signIn.ownerGeneration}>
      <CommandRegistryContext.Provider value={registry}>
      <div className="shell swift-shell" data-sidebar-collapsed={sidebarLayout.collapsed || undefined} data-sidebar-hidden={sidebarLayout.hidden || undefined}
        style={{ "--sidebar-width": `${sidebarLayout.width}px` } as React.CSSProperties}>
        <div className="window-drag-strip" data-tauri-drag-region="true" />
        {sidebarLayout.hidden && <button type="button" className="icon-button sidebar-reveal" aria-label={t("sidebarShow")} title={`${t("sidebarShow")} ⌘B`}
          onClick={sidebarLayout.toggleHidden}><Icon name="sidebarRight" /></button>}
        <aside className="sidebar">
          <div className="arca-brand" aria-label={t("product")}>
            <img className="arca-brand-light" src={arcaLockupLight} alt={t("product")} draggable={false} />
            <img className="arca-brand-dark" src={arcaLockupDark} alt="" aria-hidden="true" draggable={false} />
          </div>
          {!sidebarLayout.collapsed && <button type="button" className="icon-button subtle sidebar-hide" aria-label={t("sidebarHide")} title={`${t("sidebarHide")} ⌘B`}
            onClick={sidebarLayout.toggleHidden}><Icon name="sidebarRight" /></button>}
          <nav className="primary-nav" aria-label={t("primaryNavigation")}>
            {PLACES.map((to) => (
              <button key={to} type="button" aria-current={place === to ? "page" : undefined} className="nav-button"
                aria-label={to === "agent" && news ? t("agentUnread") : t(to)} title={t(to)} onClick={() => goTo(to)}>
                <span className="nav-glyph">{to === "notetaker" ? <SwiftGlyph name="library" /> : to === "agent" ? <ArcaPet size="nav" /> : <Icon name="globe" />}
                  {to === "agent" && news && <span className="thread-live" data-status={news} />}</span>
                <span>{t(to)}</span>
              </button>
            ))}
          </nav>
          <ThreadList chat={chat} active={place === "agent"} onOpen={openChat} />
          <div className="sidebar-bottom">
            <RecordControl controller={capture} variant="sidebar" onRecord={() => void startRecording()} canManage={Boolean(identity || data.localMeetings) && capture.isCurrent} showIssue={recordRequested || capture.state.phase !== "idle"} />
            <button type="button" className="account-chip" onClick={openProfile} aria-label={t("account")} aria-haspopup="dialog"
              aria-expanded={sheet !== null} title={identity?.email || t("account")}>
              <span className="initial-avatar" aria-hidden="true">{(accountName ?? identity?.email ?? t("me")).slice(0, 1).toUpperCase()}</span>
              <span className="account-chip-stack">
                <span className="account-chip-name">{accountName ?? t("me")}</span>
                <span className="account-chip-detail">{identity?.email || t("settings")}</span>
              </span>
              <Icon name="settings" />
            </button>
          </div>
        </aside>
        {sidebarLayout.separator}
        <main className="workspace">
          {identity ? <LinkedWorkspace key={signIn.ownerGeneration} {...workspace} identity={identity} />
            : <Workspace key={signIn.ownerGeneration} {...workspace} relay={null} />}
        </main>
        {palette && <CommandPalette commands={[
          ...shellCommands({ t, here, selectedId: chat.selectedId, threadIds: order, newChat: () => openChat(null), goTo, openSettings, openThread: openChat }),
          ...[...registry.values()].flat(),
          ...extraCommands({
            t, projects: chat.projects, addProject: chat.addProject ? () => void chat.addProject!().then((added) => { if (added) openChat(null); }) : undefined,
            newScratch: openScratch, toggleSidebar: sidebarLayout.toggleHidden, newChatIn: (id) => { chat.newChatIn(id); openChat(null); },
            pinProject: chat.updateProject ? (id, pinned) => void chat.updateProject!(id, { pinned }) : undefined, setTheme,
          }),
        ]} threads={threadEntries({ t, threads: Array.isArray(chat.threads) ? chat.threads.map((thread) => ({ id: thread.id, title: thread.title,
            project: chat.projects.find((p) => p.id === thread.projectId)?.title ?? thread.projectTitle ?? null, branch: thread.branch ?? null })) : [], threadIds: order, openThread: openChat })}
          search={chat.searchMessages} onRun={runPalette} onClose={closePalette} />}
      </div>
      </CommandRegistryContext.Provider>
    </OwnerGenerationContext.Provider>
  );
}

type WorkspaceProps = {
  data: DesktopData; signIn: ReturnType<typeof useSignIn>; place: Place; chat: ReturnType<typeof useChat>;
  startWithOptions: (choice: RecordingTranscription) => void;
  onRecord: () => void; recordingState: RecordingStatus; recordingControl?: RecordingController;
  cloudProfile?: CloudProfile | null; reloadCloudProfile?: () => void;
  openProfile: () => void; sheet: Sheet; closeSheet: () => void;
  notetaker: NotetakerView & { entry: number };
  /** Which side of Recordings | Wiki is on view, kept here so a sign-in that remounts the workspace keeps it. */
  wiki: boolean; onWiki: (wiki: boolean) => void; onOpenWiki: () => void;
  /** Opens a recording, or for null the list of them. */
  onOpenRecording: (id: string | null) => void;
  onOpenPromise: (id: string) => void;
  /** Opens one My Notes note (a chat reply saved with Save). */
  onOpenNote: (id: string) => void;
  /** ⌘I: a pending new note for the Wiki (0: none). */
  newNote: number; onNewNoteTaken: () => void;
  onOpenChat: (id: string | null) => void; draft: string; onDraftUsed: () => void;
  /** Briefing "Ask about this": a new chat pre-filled with the quoted brief, not sent. */
  onAskAbout: (text: string) => void;
  /** Opens the main chat, with an unsent draft when there is one. */
  onAskAgent: (request?: AgentRequest) => void;
  /** Whose chat this is: keys the waiting first message. */
  owner: string;
  onAgentSkills: (projectId: string | undefined) => void;
};

function LinkedWorkspace(props: WorkspaceProps & { identity: AccountIdentity }) {
  const relay = useRelay(props.data, props.signIn, props.identity);
  return <Workspace {...props} relay={relay} />;
}

function Workspace(props: WorkspaceProps & { relay: ReturnType<typeof useRelay> | null }) {
  const { data, signIn, place, relay, chat, sheet } = props;
  const [calendarRequest, setCalendarRequest] = useState<CalendarDraftRequest | null>(null);
  const meetingHandoff = {
    owner: props.owner,
    ownerName: props.cloudProfile?.displayName.trim() || (signIn.state.status === "linked" ? signIn.state.identity.name : null),
    draft: (text: string) => props.onAskAgent({ text }),
    // A promise's reviewed calendar draft opens over the current place.
    openCalendar: data.calendarEvents ? setCalendarRequest : undefined,
  };
  return <MeetingHandoffContext.Provider value={meetingHandoff}>
    <Suspense fallback={<div className="workspace-loading" aria-hidden="true" />}>
      {place === "agent" ? <div className="chat-stage">
        <ChatCanvas data={data} chat={chat} onRecord={props.onRecord} draft={props.draft} onDraftUsed={props.onDraftUsed} onAskAbout={props.onAskAbout} onAgentSkills={props.onAgentSkills}
          onCalendarDraft={data.calendarEvents ? () => setCalendarRequest({ draft: emptyDraft() }) : undefined}
          welcomeExtra={<PhoneOffer signIn={signIn} />} owner={props.owner} onOpenNote={props.onOpenNote} />
        <QuestPanel key={signIn.ownerGeneration} data={data} chat={chat} onOpenPromise={props.onOpenPromise} onOpenChat={props.onOpenChat} />
      </div>
        : place === "notetaker" ? <Library key={props.notetaker.entry} data={data} relay={relay} openProfile={props.openProfile} onRecord={props.onRecord}
          recording={props.recordingState} recordingControl={props.recordingControl} focus={props.notetaker.focus} startWiki={props.wiki} onWiki={props.onWiki}
          promiseId={props.notetaker.promiseId} noteId={props.notetaker.noteId} newNote={props.newNote} onNewNoteTaken={props.onNewNoteTaken} onOpenChat={props.onOpenChat} />
          : <World data={data} onOpen={props.onOpenChat} />}
    </Suspense>
    {sheet && <AccountSheet data={data} key={sheet.entry} section={sheet.section} signIn={signIn} relay={relay} cloudProfile={props.cloudProfile}
      reloadCloudProfile={props.reloadCloudProfile} onClose={props.closeSheet} onOpenPeople={props.onOpenWiki}
      transcriptionOptions={data.localMeetings?.scribe && <ScribeOptions read={data.localMeetings.scribe}
        importWav={data.localMeetings.import} onImported={props.onOpenRecording}
        start={props.recordingControl?.isCurrent && !props.recordingControl.busy && ["idle", "finished", "failed"].includes(props.recordingState.phase)
          ? props.startWithOptions : undefined} />}
      onOpenLibrary={() => props.onOpenRecording(null)} skillProjectId={sheet.skillProjectId} />}
    {calendarRequest && data.calendarEvents && <CalendarEventDraft api={data.calendarEvents} initial={calendarRequest.draft} receiptKey={calendarRequest.receiptKey}
      onWritten={() => window.dispatchEvent(new Event(CALENDAR_RECEIPT_EVENT))} onClose={() => setCalendarRequest(null)} />}
  </MeetingHandoffContext.Provider>;
}
