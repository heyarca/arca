import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { ProviderSetup } from "./components/ProviderSetup";
import { AccountSheet } from "./components/AccountSheet";
import { ArcaPet } from "./components/ArcaPet";
import { Icon } from "./components/Icon";
import { QuestPanel } from "./components/QuestPanel";
import { RecordControl } from "./components/RecordControl";
import { SwiftGlyph } from "./components/SwiftGlyph";
import { ThreadList, threadOrder } from "./components/ThreadList";
import { AppearanceProvider } from "./design/appearance";
import { desktopData } from "./data/contract";
import type { AccountIdentity, CloudProfile, DesktopData } from "./data/contract";
import type { HarnessData } from "./data/harness";
import { OwnerGenerationContext } from "./data/ownerGeneration";
import { useRecording } from "./data/recording";
import type { RecordingData, RecordingStatus } from "./data/recording";
import { useChat } from "./data/useChat";
import { useCloudProfile } from "./data/useCloudProfile";
import { useMemory } from "./data/useMemory";
import { useRelay } from "./data/useRelay";
import { useSignIn } from "./data/useSignIn";
import { ChatCanvas } from "./screens/Chat";
import type { DayViewData } from "./screens/local/Day";
import type { MemoryViewData } from "./screens/local/Memory";
import type { ConditionViewData } from "./screens/local/Condition";
import { LanguageProvider, useLanguage } from "./strings/language";
import "./styles/swift-shell.css";

// Chat is the first view and loads with the shell; every other screen loads on first visit.
const Library = lazy(() => import("./screens/Library").then((m) => ({ default: m.Library })));
const MemoryWiki = lazy(() => import("./screens/MemoryWiki").then((m) => ({ default: m.MemoryWiki })));
const Insights = lazy(() => import("./screens/Insights").then((m) => ({ default: m.Insights })));
const Connect = lazy(() => import("./screens/Connect").then((m) => ({ default: m.Connect })));
const World = lazy(() => import("./screens/World").then((m) => ({ default: m.World })));
const Actions = lazy(() => import("./screens/actions/ActionsScreen").then((m) => ({ default: m.Actions })));

// The nav is exactly these five, in this order (north star). Library opens from Memory's recent
// recordings and the Record button; the skills market lives in World; Actions lives in the quest
// panel; Profile and Settings live in the account sheet behind the bottom-left account row.
const places = ["chat", "memory", "insights", "connect", "world"] as const;
type Place = typeof places[number] | "library" | "actions";
const SETUP_SEEN = "arcaAiSetupSeen";

function setupSeen() {
  try { return localStorage.getItem(SETUP_SEEN) !== null; } catch { return false; }
}

/// The "Connect your AI" welcome opens only on a first run with no provider signed in. The engine
/// can still be starting, so the catalog is read a few times before giving up (and staying shut).
function useWelcome(data: DesktopData) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!data.providerAction || !data.listChatProviders || setupSeen()) return;
    let current = true;
    void (async () => {
      for (let attempt = 0; attempt < 10 && current; attempt++) {
        try {
          const providers = await data.listChatProviders!();
          if (!current) return;
          if (providers.some((p) => p.available)) { try { localStorage.setItem(SETUP_SEEN, "1"); } catch { /* shown again next run */ } return; }
          // A provider still being probed may turn out signed in, so wait for every answer.
          if (providers.length > 0 && !providers.some((p) => p.state === "checking")) { setOpen(true); return; }
        } catch { /* the engine is still starting */ }
        await new Promise((resolve) => setTimeout(resolve, 3000));
      }
    })();
    return () => { current = false; };
  }, [data]);
  const close = useCallback(() => { try { localStorage.setItem(SETUP_SEEN, "1"); } catch { /* per-viewer only */ } setOpen(false); }, []);
  return [open, close] as const;
}

export type LocalViewData = { day?: DayViewData; memory?: MemoryViewData; condition?: ConditionViewData };

export function App({ data = desktopData, harness, recording, localViews }: {
  data?: DesktopData; harness?: HarnessData; recording?: RecordingData; localViews?: LocalViewData;
}) {
  return <LanguageProvider><AppearanceProvider><Shell data={data} harness={harness} recording={recording} localViews={localViews} /></AppearanceProvider></LanguageProvider>;
}

type Sheet = { section: "profile" | "settings"; entry: number } | null;

function Shell({ data, harness, recording, localViews }: { data: DesktopData; harness?: HarnessData; recording?: RecordingData; localViews?: LocalViewData }) {
  const [welcome, closeWelcome] = useWelcome(data);
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (welcome) dialog.current?.showModal(); }, [welcome]);
  const [place, setPlace] = useState<Place>("chat");
  const [memoryView, setMemoryView] = useState<"pages" | "graph">("pages");
  const [sheet, setSheet] = useState<Sheet>(null);
  const [recordRequested, setRecordRequested] = useState(false);
  const [recordingRequest, setRecordingRequest] = useState(0);
  const [libraryFocus, setLibraryFocus] = useState<string | null>(null);
  const openLibrary = useCallback((recordingId: string | null) => { setLibraryFocus(recordingId); setPlace("library"); setSheet(null); }, []);
  const [draft, setDraft] = useState<{ text: string; id: number } | null>(null);
  const { t } = useLanguage();
  const signIn = useSignIn(data);
  const capture = useRecording(recording, signIn.ownerGeneration);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  const memory = useMemory(data);
  const cloudProfile = useCloudProfile(data, identity);
  const chat = useChat(data);
  // Explicit view data wins (previews); otherwise the store-backed views load.
  const views = { ...localViews, memory: localViews?.memory ?? memory.memory ?? undefined, profile: cloudProfile };
  const accountName = cloudProfile?.displayName.trim() || identity?.name?.trim() || null;
  // A new owner reads its own threads; the first render already loads them.
  const owner = useRef(signIn.ownerGeneration);
  const { newChat, reloadThreads } = chat;
  useEffect(() => {
    if (owner.current === signIn.ownerGeneration) return;
    owner.current = signIn.ownerGeneration;
    newChat();
    reloadThreads();
  }, [signIn.ownerGeneration, newChat, reloadThreads]);
  const openProfile = useCallback(() => setSheet((current) => ({ section: "profile", entry: (current?.entry ?? 0) + 1 })), []);
  const openSettings = useCallback(() => setSheet((current) => ({ section: "settings", entry: (current?.entry ?? 0) + 1 })), []);
  useEffect(() => { window.addEventListener("arca:provider-settings", openSettings); return () => window.removeEventListener("arca:provider-settings", openSettings); }, [openSettings]);
  function selectPlace(next: Place) { setPlace(next); setSheet(null); if (next === "memory") setMemoryView("pages"); }
  const openChat = useCallback((id: string | null) => {
    setPlace("chat");
    setSheet(null);
    if (id) void chat.openThread(id); else chat.newChat();
  }, [chat]);
  const startRecording = () => {
    if (!identity && !data.localMeetings) { openProfile(); return; }
    setLibraryFocus(null);
    setPlace("library");
    setSheet(null);
    setRecordRequested(true);
    setRecordingRequest((request) => request + 1);
    if (["idle", "finished", "failed"].includes(capture.state.phase)) void capture.start();
  };
  const order = threadOrder(chat.threads);
  useEffect(() => {
    function shortcut(event: KeyboardEvent) {
      if (welcome || !(event.metaKey || event.ctrlKey) || event.altKey || event.repeat) return;
      if (event.key === ",") { event.preventDefault(); openSettings(); return; }
      if (event.key === "[" && sheet?.section === "settings") { event.preventDefault(); openProfile(); return; }
      if (event.shiftKey) return;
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
  }, [openSettings, openProfile, openChat, sheet, order, welcome]);
  return (
    <OwnerGenerationContext.Provider value={signIn.ownerGeneration}>
      {welcome && <dialog ref={dialog} className="ai-welcome" onCancel={closeWelcome}><ProviderSetup data={data} onDone={closeWelcome}/></dialog>}
      <div className="shell swift-shell">
        <div className="window-drag-strip" data-tauri-drag-region="true" />
        <aside className="sidebar">
          <nav className="primary-nav" aria-label={t("primaryNavigation")}>
            {places.map((location) => (
              <button key={location} type="button" aria-current={place === location || (location === "memory" && place === "library") ? "page" : undefined}
                className="nav-button" aria-label={t(location)} title={t(location)} onClick={() => selectPlace(location)}>
                <span className="nav-glyph">{location === "chat" ? <ArcaPet size="nav" /> : location === "memory" ? <SwiftGlyph name="memory" />
                  : <Icon name={location === "insights" ? "insights" : location === "connect" ? "people" : "globe"} />}</span>
                <span>{t(location)}</span>
              </button>
            ))}
          </nav>
          <ThreadList chat={chat} active={place === "chat"} onOpen={openChat} />
          <div className="sidebar-bottom">
            <RecordControl controller={capture} variant="sidebar" onRecord={startRecording} canManage={Boolean(identity || data.localMeetings) && capture.isCurrent} showIssue={recordRequested || capture.state.phase !== "idle"} />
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
        <main className="workspace">
          {identity ? <LinkedWorkspace key={signIn.ownerGeneration} data={data} signIn={signIn} place={place} identity={identity}
            harness={harness} chat={chat} onRecord={startRecording} recordingState={capture.state} recordingRequest={recordingRequest}
            localViews={views} cloudProfile={cloudProfile} openProfile={openProfile} onNavigate={selectPlace} onOpenChat={openChat}
            memoryView={memoryView} sheet={sheet} closeSheet={() => setSheet(null)} openMemoryGraph={() => { setMemoryView("graph"); setPlace("memory"); setSheet(null); }}
            onOpenLibrary={openLibrary} libraryFocus={libraryFocus} draft={draft}
            onTry={(text) => { openChat(null); setDraft((current) => ({ text, id: (current?.id ?? 0) + 1 })); }} />
            : <Workspace key={signIn.ownerGeneration} data={data} signIn={signIn} place={place} relay={null}
              harness={harness} chat={chat} onRecord={startRecording} recordingState={capture.state} recordingRequest={recordingRequest}
              localViews={views} cloudProfile={cloudProfile} openProfile={openProfile} onNavigate={selectPlace} onOpenChat={openChat}
              memoryView={memoryView} sheet={sheet} closeSheet={() => setSheet(null)} openMemoryGraph={() => { setMemoryView("graph"); setPlace("memory"); setSheet(null); }}
            onOpenLibrary={openLibrary} libraryFocus={libraryFocus} draft={draft}
            onTry={(text) => { openChat(null); setDraft((current) => ({ text, id: (current?.id ?? 0) + 1 })); }} />}
        </main>
      </div>
    </OwnerGenerationContext.Provider>
  );
}

type WorkspaceProps = {
  data: DesktopData; signIn: ReturnType<typeof useSignIn>; place: Place; harness?: HarnessData; chat: ReturnType<typeof useChat>;
  onRecord: () => void; recordingState: RecordingStatus; recordingRequest: number; localViews?: LocalViewData;
  cloudProfile?: CloudProfile | null; openProfile: () => void; onNavigate: (place: Place) => void; onOpenChat: (id: string | null) => void;
  memoryView: "pages" | "graph"; sheet: Sheet; closeSheet: () => void; openMemoryGraph: () => void;
  /** Opens Library from Memory's recent recordings, on one recording or the whole list. */
  onOpenLibrary: (recordingId: string | null) => void; libraryFocus: string | null;
  /** World's "Try it": a new chat with the prompt in the composer, not sent. */
  onTry: (prompt: string) => void; draft: { text: string; id: number } | null;
};

function LinkedWorkspace(props: WorkspaceProps & { identity: AccountIdentity }) {
  const relay = useRelay(props.data, props.signIn, props.identity);
  return <Workspace {...props} relay={relay} />;
}

function Workspace(props: WorkspaceProps & { relay: ReturnType<typeof useRelay> | null }) {
  const { data, signIn, place, relay, harness, chat, sheet } = props;
  return <>
    <Suspense fallback={<div className="workspace-loading" aria-hidden="true" />}>
      {place === "chat" ? <div className="chat-stage">
        <ChatCanvas data={data} chat={chat} onRecord={props.onRecord} draft={props.draft} />
        <QuestPanel key={signIn.ownerGeneration} harness={harness} chat={chat} onOpenActions={() => props.onNavigate("actions")} onOpenChat={props.onOpenChat} />
      </div>
        : place === "library" ? <Library key={props.libraryFocus ?? "all"} data={data} relay={relay} openProfile={props.openProfile} onRecord={props.onRecord} recording={props.recordingState}
          recordingRequest={props.recordingRequest} focus={props.libraryFocus} />
          : place === "memory" ? <MemoryWiki key={props.memoryView} data={data} memory={props.localViews?.memory} initialView={props.memoryView} onOpenLibrary={props.onOpenLibrary} />
            : place === "insights" ? <Insights data={data} memory={props.localViews?.memory} chat={chat} harness={harness} />
              : place === "connect" ? <Connect data={data} chat={chat} />
                : place === "world" ? <World data={data} chat={chat} onTry={props.onTry} />
                  : <Actions key={signIn.ownerGeneration} desktop={data} harness={harness} />}
    </Suspense>
    {sheet && <AccountSheet data={data} key={sheet.entry} section={sheet.section} signIn={signIn} relay={relay} cloudProfile={props.cloudProfile}
      onClose={props.closeSheet} onOpenMemory={props.openMemoryGraph} />}
  </>;
}
