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
import type { CommandRegistry, PaletteCommand, PaletteThread } from "./data/commandPalette";
import { desktopData } from "./data/contract";
import type { AccountIdentity, CloudProfile, DesktopData } from "./data/contract";
import { MeetingHandoffContext } from "./data/meetingHandoff";
import { CALENDAR_RECEIPT_EVENT, emptyDraft, type CalendarDraftRequest } from "./data/calendarEvents";
import { CalendarEventDraft } from "./components/CalendarEventDraft";
import type { HarnessData } from "./data/harness";
import { OwnerGenerationContext } from "./data/ownerGeneration";
import { useRecording } from "./data/recording";
import type { RecordingController, RecordingData, RecordingStatus } from "./data/recording";
import { useSidebarPrefs } from "./data/sidebarPrefs";
import { queueNewChatFiles } from "./data/sidebarDrafts";
import { isListed, isSettled, isSnoozed, needsAttention } from "./data/threadStatus";
import { useChat } from "./data/useChat";
import { requestSettingsSection, SETTINGS_SECTION_EVENT } from "./data/settingsNav";
import type { RecordingTranscription } from "./data/localMeetings";
import { keyOf, resolveChoice, useLoadShortcuts } from "./data/shortcuts";
import { useCloudProfile } from "./data/useCloudProfile";
import { useMemory } from "./data/useMemory";
import { useRecaps } from "./data/recaps";
import { RecapToast } from "./components/actions/RecapToast";
import { useRelay } from "./data/useRelay";
import { useSignIn } from "./data/useSignIn";
import { ChatCanvas } from "./screens/Chat";
import { isMainThread } from "./data/threadSections";
import { useNotchTalk } from "./components/talk/useNotchTalk";
import type { DayViewData } from "./screens/local/Day";
import type { MemoryViewData } from "./screens/local/Memory";
import type { ConditionViewData } from "./screens/local/Condition";
import { LanguageProvider, useLanguage } from "./strings/language";
import arcaLockupDark from "./assets/brand/Arca-dark.svg?no-inline";
import arcaLockupLight from "./assets/brand/Arca-light.svg?no-inline";
import "./styles/swift-shell.css";

// Chat is the first view and loads with the shell; every other screen loads on first visit.
const Library = lazy(() => import("./screens/Library").then((m) => ({ default: m.Library })));
const MemoryWiki = lazy(() => import("./screens/MemoryWiki").then((m) => ({ default: m.MemoryWiki })));
const Insights = lazy(() => import("./screens/ActionsPlace").then((m) => ({ default: m.ActionsPlace })));
const World = lazy(() => import("./screens/World").then((m) => ({ default: m.World })));
const Actions = lazy(() => import("./screens/actions/ActionsScreen").then((m) => ({ default: m.Actions })));

// The nav is exactly these four, in this order. Library opens from Memory's recent
// recordings and the Record button; the skills market lives in World; Actions lives in the quest
// panel; Profile and Settings live in the account sheet behind the bottom-left account row.
const places = ["chat", "memory", "insights", "world"] as const;
type Place = typeof places[number] | "library" | "actions";
const LAST_SPOT_KEY = "arca:lastSpot";
function readLastSpot(): { place?: string; thread?: string | null } | null {
  try { const value = JSON.parse(localStorage.getItem(LAST_SPOT_KEY) ?? "null"); return value && typeof value === "object" ? value : null; } catch { return null; }
}
export type LocalViewData = { day?: DayViewData; memory?: MemoryViewData; condition?: ConditionViewData };

export function App({ data = desktopData, harness, recording, localViews }: {
  data?: DesktopData; harness?: HarnessData; recording?: RecordingData; localViews?: LocalViewData;
}) {
  return <LanguageProvider><AppearanceProvider><Shell data={data} harness={harness} recording={recording} localViews={localViews} /></AppearanceProvider></LanguageProvider>;
}

/** `skillProjectId`: only when `/agent-skills` opened Settings, the chat's project to preview. */
/** What the main chat opens with. Nothing is sent. */
type AgentRequest = { text?: string };
type Sheet = { section: "profile" | "settings"; entry: number; skillProjectId?: string } | null;

function Shell({ data, harness, recording, localViews }: { data: DesktopData; harness?: HarnessData; recording?: RecordingData; localViews?: LocalViewData }) {
  const [place, setPlace] = useState<Place>("chat");
  const [memoryEntry, setMemoryEntry] = useState(0);
  const [memoryPromiseId, setMemoryPromiseId] = useState<string>();
  const [memoryNoteId, setMemoryNoteId] = useState<string>();
  // ⌘I: a count the Memory screen takes once to open a new blank note (0: none pending).
  const [newNote, setNewNote] = useState(0);
  const takeNewNote = useCallback(() => setNewNote(0), []);
  const [sheet, setSheet] = useState<Sheet>(null);
  const [palette, setPalette] = useState(false);
  const [registry] = useState<CommandRegistry>(() => new Map());
  const [recordRequested, setRecordRequested] = useState(false);
  const [libraryFocus, setLibraryFocus] = useState<string | null>(null);
  // Memory's "See all" (no recording) lands on the search field; the Record button does not.
  const [librarySearch, setLibrarySearch] = useState(false);
  const openLibrary = useCallback((recordingId: string | null) => { setLibraryFocus(recordingId); setLibrarySearch(recordingId === null); setPlace("library"); setSheet(null); }, []);
  const [draft, setDraft] = useState("");
  const consumeDraft = useCallback(() => setDraft(""), []);
  // Something for the main chat that arrived before the thread list said which chat that is.
  const [waiting, setWaiting] = useState<AgentRequest | null>(null);
  const { t } = useLanguage();
  const sidebarLayout = useSidebarResize();
  const signIn = useSignIn(data);
  const capture = useRecording(recording, signIn.ownerGeneration);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  const memory = useMemory(data);
  const { profile: cloudProfile, reload: reloadCloudProfile } = useCloudProfile(data, identity);
  const chat = useChat(data);
  // Recaps are written locally for each finished day, week and month; a new one raises a toast, a system notice and the Actions badge.
  const [recapToOpen, setRecapToOpen] = useState<string | null>(null);
  const { lang } = useLanguage();
  const recaps = useRecaps(data, lang, useCallback((doc: import("./data/actionsApi").RecapDoc) => {
    if (document.hasFocus() || typeof Notification === "undefined") return;
    void (data.chatAlerts?.enabled() ?? Promise.resolve(true)).then((on) => {
      if (!on) return;
      const kind = t(doc.kind === "day" ? "recapKindDay" : doc.kind === "week" ? "recapKindWeek" : "recapKindMonth");
      const note = new Notification(t("recapReadyToast").replace("{kind}", kind));
      note.onclick = () => { window.focus(); setPlace("insights"); setRecapToOpen(doc.id); };
    }).catch(() => undefined);
  }, [data]));
  const owner = identity ? `${identity.organizationId}:${identity.userId}` : "local";
  const sidebarPrefs = useSidebarPrefs();
  const threadList = Array.isArray(chat.threads) ? chat.threads : null;
  const mainThread = useMemo(() => threadList ? threadList.find((thread) => thread.id === sidebarPrefs.mainThread && thread.archived !== true)
    ?? threadList.find((thread) => thread.archived !== true && isMainThread(thread)) : undefined, [threadList, sidebarPrefs.mainThread]);
  // The notch shows the main chat, opens Actions for a to-do without a chat, and talks to the main chat.
  useNotchTalk(data, mainThread);
  // Explicit view data wins (previews); otherwise the store-backed views load.
  const views = { ...localViews, memory: localViews?.memory ?? memory.memory ?? undefined, profile: cloudProfile };
  const accountName = cloudProfile?.displayName.trim() || identity?.name?.trim() || null;
  // A new owner reads its own threads; the first render already loads them.
  const ownerGeneration = useRef(signIn.ownerGeneration);
  const { newChat, reloadThreads } = chat;
  useEffect(() => {
    if (ownerGeneration.current === signIn.ownerGeneration) return;
    ownerGeneration.current = signIn.ownerGeneration;
    newChat();
    reloadThreads();
  }, [signIn.ownerGeneration, newChat, reloadThreads]);
  const openProfile = useCallback(() => setSheet((current) => ({ section: "profile", entry: (current?.entry ?? 0) + 1 })), []);
  const openSettings = useCallback(() => setSheet((current) => ({ section: "settings", entry: (current?.entry ?? 0) + 1 })), []);
  // Settings imported sessions: the sidebar reads the engine's threads and projects again.
  useEffect(() => { window.addEventListener("arca:threads-changed", reloadThreads); return () => window.removeEventListener("arca:threads-changed", reloadThreads); }, [reloadThreads]);
  useEffect(() => { window.addEventListener("arca:provider-settings", openSettings); return () => window.removeEventListener("arca:provider-settings", openSettings); }, [openSettings]);
  const selectPlace = useCallback((next: Place) => { setPlace(next); setSheet(null); setWaiting(null); if (next === "memory") { setMemoryPromiseId(undefined); setMemoryNoteId(undefined); setMemoryEntry((entry) => entry + 1); } }, []);
  // `/agent-skills` opens Settings on Agent Skills for the chat's project. The project rides on
  // this one sheet, so Settings opened any other way starts with no project chosen.
  const openAgentSkills = useCallback((projectId: string | undefined) => {
    requestSettingsSection("skills");
    setSheet((current) => ({ section: "settings", entry: (current?.entry ?? 0) + 1, skillProjectId: projectId }));
  }, []);
  function openPromise(id: string) { selectPlace("memory"); setMemoryPromiseId(id); }
  // A memoized chat row receives this; it must keep one identity while replies stream.
  const openNote = useCallback((id: string) => { selectPlace("memory"); setMemoryNoteId(id); }, [selectPlace]);
  const startNote = useCallback(() => {
    if (!data.myNotes) return;
    setSheet(null);
    setPlace((current) => {
      if (current !== "memory") { setMemoryPromiseId(undefined); setMemoryEntry((entry) => entry + 1); }
      return "memory";
    });
    setNewNote((n) => n + 1);
  }, [data.myNotes]);
  // ⌘[ and ⌘] walk the chats visited, like a browser (T3 navigation.back / forward).
  const visited = useRef<{ stack: (string | null)[]; at: number; replaying: boolean }>({ stack: [null], at: 0, replaying: false });
  const openChat = useCallback((id: string | null) => {
    const trail = visited.current;
    if (!trail.replaying && trail.stack[trail.at] !== id) {
      trail.stack = [...trail.stack.slice(0, trail.at + 1), id].slice(-50);
      trail.at = trail.stack.length - 1;
    }
    setDraft("");
    setWaiting(null);
    setPlace("chat");
    setSheet(null);
    if (id) void chat.openThread(id); else chat.newChat();
  }, [chat]);
  /** The agent is one conversation: this opens the main chat, or before there is one, the composer that starts it. */
  const openAgent = useCallback((request: AgentRequest = {}) => {
    if (!threadList) { setPlace("chat"); setSheet(null); setWaiting(request); return; }
    // A main chat this window just made may not be on the list yet.
    const id = mainThread?.id ?? (chat.selectedId === sidebarPrefs.mainThread ? chat.selectedId : null);
    openChat(id);
    if (!id) chat.startMain();
    if (request.text) setDraft(request.text);
  }, [threadList, mainThread, sidebarPrefs.mainThread, chat, openChat]);
  useEffect(() => { if (waiting && threadList) openAgent(waiting); }, [waiting, threadList, openAgent]);
  // Briefing "Ask about this": an ordinary new chat with the quoted brief in the composer.
  const askAbout = useCallback((text: string) => { openChat(null); setDraft(text); }, [openChat]);
  const openThreadFromAlert = chat.openThread;
  useEffect(() => data.chatAlerts?.onOpen(id => {
    setSheet(null);
    setPlace("chat");
    setDraft("");
    void openThreadFromAlert(id);
  }), [data, openThreadFromAlert]);
  // Arca in the notch: a meeting row opens it in the library; files dropped there start a new chat.
  const notch = data.system?.notch;
  useEffect(() => notch?.onOpenMeeting(openLibrary), [notch, openLibrary]);
  // A finished or failed background recording raises a native alert; its click opens the same item.
  useEffect(() => data.chatAlerts?.onOpenMeeting?.(id => {
    openLibrary(id);
    if (id === null) setLibrarySearch(false);
  }), [data.chatAlerts, openLibrary]);
  // The notch draws the same Arca in the same saved color.
  const { characterId } = useAppearance();
  useEffect(() => { notch?.setCharacter?.(characterId === DEFAULT_CHARACTER_ID ? null : characterHue(characterId)); }, [notch, characterId]);
  useEffect(() => notch?.onAttach(files => {
    openChat(null);
    queueNewChatFiles(files.map(file => new File([file.bytes], file.name)));
  }), [notch, openChat]);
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
  function trySkill(text: string) {
    openChat(null);
    setDraft(text);
  }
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
    setLibraryFocus(null);
    setLibrarySearch(false);
    setPlace("library");
    setSheet(null);
  };
  // Launch: back where the person left off (screen and chat); the first launch opens the main chat.
  const restored = useRef(false);
  useEffect(() => {
    if (restored.current || !threadList) return;
    restored.current = true;
    const spot = readLastSpot();
    const place = spot?.place && (places as readonly string[]).concat("library", "actions").includes(spot.place) ? spot.place as Place : "chat";
    if (place !== "chat") { setPlace(place); return; }
    const thread = threadList.find((row) => row.id === spot?.thread && row.archived !== true) ?? mainThread;
    if (thread) void chat.openThread(thread.id);
  }, [threadList, mainThread, chat]);
  useEffect(() => {
    if (!restored.current) return;
    try { localStorage.setItem(LAST_SPOT_KEY, JSON.stringify({ place, thread: chat.selectedId })); } catch { /* not remembered; next launch opens the main chat */ }
  }, [place, chat.selectedId]);
  // The Actions place (to-dos and asks) is the "insights" place, named Actions in the nav.
  useEffect(() => notch?.onOpenActions?.(() => { setPlace("insights"); setSheet(null); }), [notch]);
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
      // ⌘I is a new note in Memory, from anywhere in the app.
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
  const runPalette = useCallback((row: PaletteCommand | PaletteThread) => { setPalette(false); row.run(); }, []);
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
            {places.map((location) => (
              <button key={location} type="button" aria-current={place === location || (location === "memory" && place === "library") ? "page" : undefined}
                className="nav-button" aria-label={t(location)} title={t(location)} onClick={() => selectPlace(location)}>
                <span className="nav-glyph">{location === "chat" ? <ArcaPet size="nav" /> : location === "memory" ? <SwiftGlyph name="memory" />
                  : <Icon name={location === "insights" ? "insights" : "globe"} />}</span>
                <span>{t(location)}</span>
                {location === "insights" && recaps.unseen.length > 0 && <span className="nav-badge" aria-label={t("recapBadge").replace("{count}", String(recaps.unseen.length))}>{recaps.unseen.length}</span>}
              </button>
            ))}
          </nav>
          <ThreadList chat={chat} active={place === "chat"} onOpen={openChat} />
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
          {identity ? <LinkedWorkspace key={signIn.ownerGeneration} data={data} signIn={signIn} place={place} identity={identity}
            harness={harness} chat={chat} onRecord={() => void startRecording()} startWithOptions={startRecording} recordingState={capture.state} recordingControl={capture}
            localViews={views} cloudProfile={cloudProfile} reloadCloudProfile={reloadCloudProfile} openProfile={openProfile} onNavigate={selectPlace} onOpenChat={openChat}
            memoryEntry={memoryEntry} memoryPromiseId={memoryPromiseId} onOpenPromise={openPromise} memoryNoteId={memoryNoteId} onOpenNote={openNote} sheet={sheet} closeSheet={() => setSheet(null)} openPeople={() => selectPlace("memory")}
            onOpenLibrary={openLibrary} libraryFocus={libraryFocus} librarySearch={librarySearch} draft={draft} onDraftUsed={consumeDraft} onTry={trySkill} onAskAbout={askAbout} onAskAgent={openAgent} owner={owner} recaps={recaps} openRecap={recapToOpen} onOpenedRecap={() => setRecapToOpen(null)}
            newNote={newNote} onNewNoteTaken={takeNewNote}
            onAgentSkills={openAgentSkills} />
            : <Workspace key={signIn.ownerGeneration} data={data} signIn={signIn} place={place} relay={null}
              harness={harness} chat={chat} onRecord={() => void startRecording()} startWithOptions={startRecording} recordingState={capture.state} recordingControl={capture}
              localViews={views} cloudProfile={cloudProfile} reloadCloudProfile={reloadCloudProfile} openProfile={openProfile} onNavigate={selectPlace} onOpenChat={openChat}
              memoryEntry={memoryEntry} memoryPromiseId={memoryPromiseId} onOpenPromise={openPromise} memoryNoteId={memoryNoteId} onOpenNote={openNote} sheet={sheet} closeSheet={() => setSheet(null)} openPeople={() => selectPlace("memory")}
              onOpenLibrary={openLibrary} libraryFocus={libraryFocus} librarySearch={librarySearch} draft={draft} onDraftUsed={consumeDraft} onTry={trySkill} onAskAbout={askAbout} onAskAgent={openAgent} owner={owner} recaps={recaps} openRecap={recapToOpen} onOpenedRecap={() => setRecapToOpen(null)}
              newNote={newNote} onNewNoteTaken={takeNewNote}
              onAgentSkills={openAgentSkills} />}
        </main>
        {recaps.fresh && place !== "insights" && <RecapToast doc={recaps.fresh} onDismiss={recaps.dismissFresh}
          onWatch={() => { const id = recaps.fresh!.id; recaps.dismissFresh(); selectPlace("insights"); setRecapToOpen(id); }} />}
        {palette && <CommandPalette commands={[
          ...shellCommands({ t, place, selectedId: chat.selectedId, threadIds: order, newChat: () => openChat(null), goTo: selectPlace, openSettings, openThread: openChat }),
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
  data: DesktopData; signIn: ReturnType<typeof useSignIn>; place: Place; harness?: HarnessData; chat: ReturnType<typeof useChat>;
  startWithOptions: (choice: RecordingTranscription) => void;
  onRecord: () => void; recordingState: RecordingStatus; recordingControl?: RecordingController; localViews?: LocalViewData;
  cloudProfile?: CloudProfile | null; reloadCloudProfile?: () => void;
  openProfile: () => void; onNavigate: (place: Place) => void; onOpenChat: (id: string | null) => void;
  memoryEntry: number; memoryPromiseId?: string; onOpenPromise: (id: string) => void;
  /** Opens Memory on one My Notes note (a chat reply saved with Save). */
  memoryNoteId?: string; onOpenNote: (id: string) => void; sheet: Sheet; closeSheet: () => void; openPeople: () => void;
  /** Opens Library from Memory's recent recordings, on one recording or the whole list. */
  onOpenLibrary: (recordingId: string | null) => void; libraryFocus: string | null; librarySearch: boolean;
  /** World's "Try it": a new chat with the prompt in the composer, not sent. */
  onTry: (prompt: string) => void; draft: string; onDraftUsed: () => void;
  /** Briefing "Ask about this": a new chat pre-filled with the quoted brief, not sent. */
  onAskAbout: (text: string) => void;
  /** Opens the main chat, with an unsent draft when there is one. */
  onAskAgent: (request?: AgentRequest) => void;
  /** Whose chat this is: keys the waiting first message. */
  owner: string;
  onAgentSkills: (projectId: string | undefined) => void;
  recaps: import("./data/recaps").Recaps; openRecap: string | null; onOpenedRecap: () => void;
  /** ⌘I: a pending new note for Memory (0: none). */
  newNote: number; onNewNoteTaken: () => void;
};

function LinkedWorkspace(props: WorkspaceProps & { identity: AccountIdentity }) {
  const relay = useRelay(props.data, props.signIn, props.identity);
  return <Workspace {...props} relay={relay} />;
}

function Workspace(props: WorkspaceProps & { relay: ReturnType<typeof useRelay> | null }) {
  const { data, signIn, place, relay, harness, chat, sheet } = props;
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
      {place === "chat" ? <div className="chat-stage">
        <ChatCanvas data={data} chat={chat} onRecord={props.onRecord} draft={props.draft} onDraftUsed={props.onDraftUsed} onAskAbout={props.onAskAbout} onAgentSkills={props.onAgentSkills}
          onCalendarDraft={data.calendarEvents ? () => setCalendarRequest({ draft: emptyDraft() }) : undefined}
          welcomeExtra={<PhoneOffer signIn={signIn} />} owner={props.owner} onOpenNote={props.onOpenNote} />
        <QuestPanel key={signIn.ownerGeneration} data={data} chat={chat} onOpenPromise={props.onOpenPromise} onOpenChat={props.onOpenChat} />
      </div>
        : place === "library" ? <Library key={props.libraryFocus ?? "all"} data={data} relay={relay} openProfile={props.openProfile} onRecord={props.onRecord} recording={props.recordingState}
          recordingControl={props.recordingControl}
          focus={props.libraryFocus} startSearching={props.librarySearch} onOpenChat={props.onOpenChat} />
          : place === "memory" && data.localMeetings ? <Library key={`wiki${props.memoryEntry}`} data={data} relay={relay} openProfile={props.openProfile} onRecord={props.onRecord}
            recording={props.recordingState} recordingControl={props.recordingControl} startWiki promiseId={props.memoryPromiseId} noteId={props.memoryNoteId} onOpenChat={props.onOpenChat}
            newNote={props.newNote} onNewNoteTaken={props.onNewNoteTaken} />
          : place === "memory" ? <MemoryWiki key={props.memoryEntry} initialPromiseId={props.memoryPromiseId} initialNoteId={props.memoryNoteId} data={data} onOpenChat={props.onOpenChat} onOpenLibrary={props.onOpenLibrary}
            newNote={props.newNote} onNewNoteTaken={props.onNewNoteTaken} />
            : place === "insights" ? <Insights data={data} memory={props.localViews?.memory} chat={chat} harness={harness} recaps={props.recaps}
              onOpenPromise={props.onOpenPromise} onOpenChat={props.onOpenChat} onOpenRuns={() => props.onNavigate("actions")} onOpenMeeting={props.onOpenLibrary} openRecap={props.openRecap} onOpenedRecap={props.onOpenedRecap} />
                : place === "world" ? <World data={data} onOpen={props.onOpenChat} />
                  : <Actions key={signIn.ownerGeneration} desktop={data} harness={harness} onOpenPromise={props.onOpenPromise} />}
    </Suspense>
    {sheet && <AccountSheet data={data} key={sheet.entry} section={sheet.section} signIn={signIn} relay={relay} cloudProfile={props.cloudProfile}
      reloadCloudProfile={props.reloadCloudProfile} onClose={props.closeSheet} onOpenPeople={props.openPeople}
      transcriptionOptions={data.localMeetings?.scribe && <ScribeOptions read={data.localMeetings.scribe}
        importWav={data.localMeetings.import} onImported={props.onOpenLibrary}
        start={props.recordingControl?.isCurrent && !props.recordingControl.busy && ["idle", "finished", "failed"].includes(props.recordingState.phase)
          ? props.startWithOptions : undefined} />}
      onOpenLibrary={() => props.onOpenLibrary(null)} skillProjectId={sheet.skillProjectId} />}
    {calendarRequest && data.calendarEvents && <CalendarEventDraft api={data.calendarEvents} initial={calendarRequest.draft} receiptKey={calendarRequest.receiptKey}
      onWritten={() => window.dispatchEvent(new Event(CALENDAR_RECEIPT_EVENT))} onClose={() => setCalendarRequest(null)} />}
  </MeetingHandoffContext.Provider>;
}
