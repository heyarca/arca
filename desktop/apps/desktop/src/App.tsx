import { useCallback, useEffect, useState } from "react";
import { ArcaPet } from "./components/ArcaPet";
import { Icon } from "./components/Icon";
import { RecordControl } from "./components/RecordControl";
import { SwiftGlyph } from "./components/SwiftGlyph";
import { AppearanceProvider } from "./design/appearance";
import { desktopData } from "./data/contract";
import type { AccountIdentity, CloudProfile, DesktopData } from "./data/contract";
import type { HarnessData } from "./data/harness";
import { OwnerGenerationContext } from "./data/ownerGeneration";
import { useRecording } from "./data/recording";
import type { RecordingData, RecordingStatus } from "./data/recording";
import { useCloudProfile } from "./data/useCloudProfile";
import { useMemory } from "./data/useMemory";
import { useRelay } from "./data/useRelay";
import { useSignIn } from "./data/useSignIn";
import { Actions } from "./screens/actions/ActionsScreen";
import { Chat } from "./screens/Chat";
import { Library } from "./screens/Library";
import { Profile } from "./screens/Profile";
import { Day } from "./screens/local/Day";
import type { DayViewData } from "./screens/local/Day";
import { Memory } from "./screens/local/Memory";
import type { MemoryViewData } from "./screens/local/Memory";
import { Condition } from "./screens/local/Condition";
import type { ConditionViewData } from "./screens/local/Condition";
import { LanguageProvider, useLanguage } from "./strings/language";
import "./styles/swift-shell.css";

const places = ["chat", "library", "actions", "profile"] as const;
type Place = typeof places[number] | "day" | "memory" | "condition";
export type LocalViewData = { day?: DayViewData; memory?: MemoryViewData; condition?: ConditionViewData };

export function App({ data = desktopData, harness, recording, localViews }: {
  data?: DesktopData; harness?: HarnessData; recording?: RecordingData; localViews?: LocalViewData;
}) {
  return <LanguageProvider><AppearanceProvider><Shell data={data} harness={harness} recording={recording} localViews={localViews} /></AppearanceProvider></LanguageProvider>;
}

function Shell({ data, harness, recording, localViews }: { data: DesktopData; harness?: HarnessData; recording?: RecordingData; localViews?: LocalViewData }) {
  const [place, setPlace] = useState<Place>("chat");
  const [settings, setSettings] = useState(false);
  const [profileEntry, setProfileEntry] = useState(0);
  const [recordRequested, setRecordRequested] = useState(false);
  const [recordingRequest, setRecordingRequest] = useState(0);
  const { t } = useLanguage();
  const signIn = useSignIn(data);
  const capture = useRecording(recording, signIn.ownerGeneration);
  const identity = signIn.state.status === "linked" ? signIn.state.identity : null;
  const memory = useMemory(data);
  const cloudProfile = useCloudProfile(data, identity);
  // Explicit view data wins (previews); otherwise the store-backed views load.
  const views = { ...localViews, memory: localViews?.memory ?? memory.memory ?? undefined, profile: cloudProfile };
  const accountName = cloudProfile?.displayName.trim() || identity?.name?.trim() || null;
  const openProfile = useCallback(() => { setPlace("profile"); setSettings(false); setProfileEntry((entry) => entry + 1); }, []);
  const openSettings = useCallback(() => { setPlace("profile"); setSettings(true); setProfileEntry((entry) => entry + 1); }, []);
  function selectPlace(next: Place) { setPlace(next); setSettings(false); if (next === "profile") setProfileEntry((entry) => entry + 1); }
  const startRecording = () => {
    if (!identity) { openProfile(); return; }
    setPlace("library");
    setRecordRequested(true);
    setRecordingRequest((request) => request + 1);
    if (["idle", "finished", "failed"].includes(capture.state.phase)) void capture.start();
  };
  useEffect(() => {
    function shortcut(event: KeyboardEvent) {
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.repeat) return;
      if (event.key === ",") { event.preventDefault(); openSettings(); }
      if (event.key === "[" && place === "profile") { event.preventDefault(); openProfile(); }
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [openSettings, openProfile, place]);
  return (
    <OwnerGenerationContext.Provider value={signIn.ownerGeneration}>
      <div className="shell swift-shell">
        <div className="window-drag-strip" data-tauri-drag-region="true" />
        <aside className="sidebar">
          <nav className="primary-nav" aria-label={t("primaryNavigation")}>
            {places.map((location) => (
              <button key={location} type="button" aria-current={place === location ? "page" : undefined}
                className="nav-button" aria-label={t(location)} title={t(location)} onClick={() => selectPlace(location)}>
                <span className="nav-glyph">{location === "chat" ? <ArcaPet size="nav" /> : <SwiftGlyph name={location} />}</span>
                <span>{t(location)}</span>
              </button>
            ))}
            <div className="local-nav-label">{t("onThisMac")}</div>
            {(["day", "memory", "condition"] as const).map((location) => (
              <button key={location} type="button" className="nav-button" aria-label={t(location)}
                aria-current={place === location ? "page" : undefined} title={t(location)} onClick={() => selectPlace(location)}>
                <span className="nav-glyph"><SwiftGlyph name={location} /></span><span>{t(location)}</span>
              </button>
            ))}
          </nav>
          <div className="sidebar-bottom">
            <RecordControl controller={capture} variant="sidebar" onRecord={startRecording} canManage={Boolean(identity) && capture.isCurrent} showIssue={recordRequested || capture.state.phase !== "idle"} />
            <div className="device-presence"><span aria-hidden="true" />{t("thisMac")}</div>
            <button type="button" className="account-chip" onClick={openProfile} aria-label={t("account")} title={identity?.email || t("profile")}>
              <span className="initial-avatar" aria-hidden="true">{(accountName ?? identity?.email ?? t("me")).slice(0, 1).toUpperCase()}</span>
              <span className="account-chip-stack">
                <span className="account-chip-name">{accountName ?? t("me")}</span>
                {identity && <span className="account-chip-email">{identity.email}</span>}
              </span><Icon name="chevron" />
            </button>
          </div>
        </aside>
        <main className="workspace">
          {identity ? <LinkedWorkspace key={signIn.ownerGeneration} data={data} signIn={signIn} place={place}
            openProfile={openProfile} identity={identity} harness={harness} onRecord={startRecording} settings={settings} profileEntry={profileEntry} recordingState={capture.state} recordingRequest={recordingRequest} localViews={views} cloudProfile={views.profile} onNavigate={selectPlace} />
            : <Workspace key={signIn.ownerGeneration} data={data} signIn={signIn} place={place} openProfile={openProfile}
              relay={null} harness={harness} onRecord={startRecording} settings={settings} profileEntry={profileEntry} recordingState={capture.state} recordingRequest={recordingRequest} localViews={views} cloudProfile={views.profile} onNavigate={selectPlace} />}
        </main>
      </div>
    </OwnerGenerationContext.Provider>
  );
}

type WorkspaceProps = {
  data: DesktopData; signIn: ReturnType<typeof useSignIn>; place: Place; openProfile: () => void;
  harness?: HarnessData; onRecord: () => void; settings: boolean; profileEntry: number; recordingState: RecordingStatus; recordingRequest: number; localViews?: LocalViewData; cloudProfile?: CloudProfile | null; onNavigate: (place: Place) => void;
};

function LinkedWorkspace(props: WorkspaceProps & { identity: AccountIdentity }) {
  const relay = useRelay(props.data, props.signIn, props.identity);
  return <Workspace {...props} relay={relay} />;
}

function Workspace({ data, signIn, place, openProfile, relay, harness, onRecord, settings, profileEntry, recordingState, recordingRequest, localViews, cloudProfile, onNavigate }: WorkspaceProps & { relay: ReturnType<typeof useRelay> | null }) {
  switch (place) {
    case "chat": return <Chat data={data} onRecord={onRecord} />;
    case "library": return <Library data={data} relay={relay} openProfile={openProfile} onRecord={onRecord} recording={recordingState} recordingRequest={recordingRequest} />;
    case "actions": return <Actions key={signIn.ownerGeneration} desktop={data} harness={harness} />;
    case "day": return <Day data={localViews?.day} />;
    case "memory": return <Memory data={localViews?.memory} />;
    case "condition": return <Condition data={localViews?.condition} openLink={data.openMarkdownLink} />;
    case "profile": return <Profile key={`${profileEntry}:${settings}`} signIn={signIn} relay={relay} cloudProfile={cloudProfile} initialSection={settings ? "settings" : "profile"} onNavigate={onNavigate} />;
  }
}
