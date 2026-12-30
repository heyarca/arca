import { lazy, Suspense, useEffect, useState } from "react";
import { ChatColorSection } from "../components/ChatColorSection";
import { ScreenAskSettings } from "../components/ScreenAskSettings";
import { ScreenSnapshotSettings } from "../components/ScreenSnapshotSettings";
import { SnapshotInsights } from "../components/SnapshotInsights";
import { ChatNotificationSetting } from "../components/ChatNotificationSetting";
import { BriefingSettings } from "../components/BriefingSettings";
import { Icon } from "../components/Icon";
import { ProviderSetup } from "../components/ProviderSetup";
import plusLicense from "../assets/fonts/PlusJakartaSans-OFL.txt?raw";
import pretendardLicense from "../assets/fonts/Pretendard-OFL.txt?raw";
import type { CloudProfile, DesktopData } from "../data/contract";
import { useAppearance } from "../design/appearance";
import type { Appearance } from "../design/appearance";
import type { useRelay } from "../data/useRelay";
import type { useSignIn } from "../data/useSignIn";
import { useLanguage } from "../strings/language";
import { MemoryImportPanel } from "../components/MemoryImport";
import { CloudSettings } from "../components/CloudMemory";
import { GmailMemoryPanel } from "../components/GmailMemoryPanel";
import { ConnectionsPage } from "../components/connections/ConnectionsPage";
import { Select, SelectItem } from "../components/Select";
import { SETTINGS_SECTION_EVENT, takeSettingsSection } from "../data/settingsNav";
import type { StringKey } from "../strings/catalog";
import { TransferDevices } from "../components/settings/TransferDevices";
import { AutoYes } from "../components/settings/AutoYes";
import { Account } from "./Account";
import { MeetingPreferences } from "./LocalMeetings";
import { RelayAttach } from "./RelayAttach";
import "../styles/swift-profile.css";
import "../styles/settings-sheet.css";

// The engine-backed pages load on first visit; they need the daemon's `admin` routes.
const GeneralSettings = lazy(() => import("../components/settings/GeneralSettings").then(m => ({ default: m.GeneralSettings })));
const UsagePage = lazy(() => import("../components/settings/UsagePage").then(m => ({ default: m.UsagePage })));
const StoragePage = lazy(() => import("../components/settings/StoragePage").then(m => ({ default: m.StoragePage })));
const ShortcutsPage = lazy(() => import("../components/settings/ShortcutsPage").then(m => ({ default: m.ShortcutsPage })));
const SecretsPage = lazy(() => import("../components/settings/SecretsPage").then(m => ({ default: m.SecretsPage })));
const SwiftArchive = lazy(() => import("../components/settings/SwiftArchive").then(m => ({ default: m.SwiftArchive })));
const ImportPage = lazy(() => import("../components/settings/ImportPage").then(m => ({ default: m.ImportPage })));
const TypographySection = lazy(() => import("../components/settings/TypographySection").then(m => ({ default: m.TypographySection })));
const ProjectSettingsPage = lazy(() => import("../components/settings/ProjectSettingsPage").then(m => ({ default: m.ProjectSettingsPage })));
const AgentSkillsPage = lazy(() => import("../components/AgentSkills").then(m => ({ default: m.AgentSkillsPage })));

export type SettingsSection = "account" | "general" | "providers" | "projects" | "skills" | "usage" | "storage" | "shortcuts" | "secrets" | "import" | "notifications" | "autoYes" | "briefings" | "recording" | "memory" | "connections" | "snapshots" | "screenAsk" | "devices" | "appearance" | "about";

/** The menu in four groups, set apart by space: the person and the app, what Arca hears and says, the AI and its projects, the rest. */
const sectionGroups = [
  {
    account: "settingsUi.account",
    general: "saGeneral",
    appearance: "settingsUi.appearance",
    notifications: "chatNotifications",
    shortcuts: "saShortcuts",
  },
  {
    recording: "settingsUi.recording",
    briefings: "settingsUi.briefings",
    memory: "settingsMemoryFolder",
    connections: "settingsUi.connections",
    autoYes: "autoYes.title",
    snapshots: "snapshots.title",
    screenAsk: "screenAsk.title",
    devices: "settingsUi.devices",
  },
  {
    providers: "settingsUi.providers",
    projects: "saProjects",
    skills: "agentSkills",
    secrets: "saSecrets",
    import: "saImport",
    usage: "saUsage",
    storage: "saStorage",
  },
  { about: "settingsUi.about" },
] as const satisfies Partial<Record<SettingsSection, StringKey>>[];
// A section missing from every group fails the typecheck here.
const sectionLabels: Record<SettingsSection, StringKey> = { ...sectionGroups[0], ...sectionGroups[1], ...sectionGroups[2], ...sectionGroups[3] };
const idsOf = (group: object) => Object.keys(group) as SettingsSection[];

/** Sections in list order; one without a real backing source is left out rather than shown empty. */
export function settingsSections(data?: DesktopData): SettingsSection[] {
  return idsOf(sectionLabels).filter((section) =>
    section === "general" ? Boolean(data?.admin || data?.system)
      : section === "projects" ? Boolean(data?.admin && data.listProjects)
      : section === "skills" ? Boolean(data?.agentSkillLinks && data.listProjects)
      : section === "usage" || section === "storage" || section === "shortcuts" || section === "secrets" ? Boolean(data?.admin)
      : section === "import" ? Boolean(data?.admin || data?.legacyArchive)
      : section === "providers" ? Boolean(data?.providerAction)
      : section === "notifications" ? Boolean(data?.chatAlerts)
      : section === "autoYes" ? Boolean(data?.localMeetings?.autoYes)
        : section === "briefings" ? Boolean(data?.briefings)
          : section === "recording" ? Boolean(data?.localMeetings)
            : section === "connections" ? Boolean(data?.connections)
            : section === "memory" ? Boolean(data?.notes?.openFolder || data?.cloudMemory || data?.memoryImport || data?.gmailMemory)
            : section === "snapshots" ? Boolean(data?.snapshots)
              : section === "screenAsk" ? Boolean(data?.screenAsk)
                : true);
}

// The account sheet: a list of sections on the left, the chosen one on the right, scrolling on its own.
// The account row opens Account; ⌘, opens the AI providers (or the first setting when there are none).
export function Profile({ data, signIn, relay, cloudProfile, reloadCloudProfile, initialSection = "profile", onOpenPeople, onOpenLibrary, transcriptionOptions, skillProjectId }: {
  signIn: ReturnType<typeof useSignIn>;
  relay: ReturnType<typeof useRelay> | null;
  /** The linked account's saved profile card; absent while loading or offline. */
  cloudProfile?: CloudProfile | null;
  /** Reads the saved row again after the editor saved one. */
  reloadCloudProfile?: () => void;
  data?: DesktopData;
  initialSection?: "profile" | "settings";
  /** Opens Memory on its People section. */
  onOpenPeople?: () => void;
  onOpenLibrary?: () => void;
  transcriptionOptions?: React.ReactNode;
  /** The chat's project when `/agent-skills` opened Agent Skills. */
  skillProjectId?: string;
}) {
  const { t } = useLanguage();
  const sections = settingsSections(data);
  const [section, setSection] = useState<SettingsSection>(() => {
    const asked = takeSettingsSection();
    if (asked && (sections as string[]).includes(asked)) return asked as SettingsSection;
    // ⌘, and "connect an AI" land on the providers; a host without them starts at its first setting.
    return initialSection === "profile" ? "account" : sections.find((s) => s === "providers") ?? sections.find((s) => s !== "account") ?? "account";
  });
  // ⌘U opens Usage while Settings is already open.
  useEffect(() => {
    const open = () => { const asked = takeSettingsSection(); if (asked && (sections as string[]).includes(asked)) setSection(asked as SettingsSection); };
    window.addEventListener(SETTINGS_SECTION_EVENT, open);
    return () => window.removeEventListener(SETTINGS_SECTION_EVENT, open);
  }, [sections]);
  return (
    <div className="swift-profile settings-sheet">
      <div className="settings-nav">
        <h1 className="settings-nav-title">{t("settings")}</h1>
        <div className="settings-tabs" role="tablist" aria-orientation="vertical" aria-label={t("settingsUi.sections")}>
        {sectionGroups.flatMap((group) => idsOf(group).filter((id) => sections.includes(id)).map((id, at) => (
          <button key={id} type="button" role="tab" id={`settings-tab-${id}`} aria-controls="settings-pane" aria-selected={id === section}
            className="settings-nav-item" data-group={at === 0 || undefined} onClick={() => setSection(id)}>
            {t(sectionLabels[id])}
          </button>
        )))}
        </div>
      </div>
      <div className="settings-pane" key={section} id="settings-pane" role="tabpanel" aria-labelledby={`settings-tab-${section}`}>
        <h2 className="settings-pane-title">{t(sectionLabels[section])}</h2>
        {section === "account" ? <>
          <Account signIn={signIn} relay={relay} cloudProfile={cloudProfile} saveCloudProfile={data?.saveCloudProfile} onProfileSaved={reloadCloudProfile} />
          {onOpenPeople && <SettingsRow label={t("profileUi.peopleYouMet")} action={t("profileUi.seeEveryone")} onClick={onOpenPeople} />}
        </>
          : section === "autoYes" && data?.localMeetings?.autoYes ? <>
            <AutoYes api={data.localMeetings.autoYes} account={signIn.state.status === "linked" ? signIn.state.identity.email : null} />
            <TransferDevices api={data.localMeetings} />
          </>
          : section === "general" && data ? <Suspense fallback={null}><GeneralSettings data={data} /></Suspense>
          : section === "projects" && data ? <Suspense fallback={null}><ProjectSettingsPage data={data} /></Suspense>
          : section === "skills" && data ? <Suspense fallback={null}><AgentSkillsPage data={data} initialProjectId={skillProjectId} /></Suspense>
          : section === "usage" && data?.admin ? <Suspense fallback={null}><UsagePage admin={data.admin} /></Suspense>
          : section === "storage" && data?.admin ? <Suspense fallback={null}><StoragePage admin={data.admin} meetings={data.localMeetings} /></Suspense>
          : section === "shortcuts" && data?.admin ? <Suspense fallback={null}><ShortcutsPage admin={data.admin} /></Suspense>
          : section === "secrets" && data?.admin ? <Suspense fallback={null}><SecretsPage admin={data.admin} /></Suspense>
          : section === "import" && data ? <Suspense fallback={null}>
            {data.legacyArchive && (signIn.state.status === "linked" ? <SwiftArchive key={signIn.ownerGeneration} api={data.legacyArchive} account={signIn.state.identity.email} onOpenLibrary={onOpenLibrary} />
              : <p className="settings-note">{t("archive.signIn")}</p>)}
            {data.admin && <ImportPage admin={data.admin} onImported={() => window.dispatchEvent(new Event("arca:threads-changed"))} />}
          </Suspense>
          : section === "providers" && data ? <ProviderSetup data={data} />
            : section === "notifications" && data?.chatAlerts ? <ChatNotificationSetting api={data.chatAlerts} />
              : section === "briefings" && data?.briefings ? <BriefingSettings api={data.briefings} />
                : section === "recording" && data?.localMeetings ? <>
                  {transcriptionOptions}
                  <MeetingPreferences api={data.localMeetings} providers={data.listChatProviders} />
                </>
                : section === "connections" && data?.connections ? <ConnectionsPage key={signIn.ownerGeneration} data={data} />
                : section === "memory" && data && (data.notes?.openFolder || data.cloudMemory || data.memoryImport || data.gmailMemory) ? <MemorySettings key={signIn.ownerGeneration} data={data} signIn={signIn} />

                : section === "snapshots" && data?.snapshots ? <><ScreenSnapshotSettings api={data.snapshots} /><SnapshotInsights api={data.snapshots} listProjects={data.listProjects} /></>
                  : section === "screenAsk" && data?.screenAsk ? <ScreenAskSettings api={data.screenAsk} />
                  : section === "devices" ? <Devices relay={relay} signIn={signIn} />
                  : section === "appearance" ? <><AppearanceSection /><ChatColorSection /><Suspense fallback={null}><TypographySection /></Suspense><LanguageSection /></>
                    : <About appInfo={data?.appInfo} />}
      </div>
    </div>
  );
}

/** Settings → Memory: bring in what the Mac already holds, and the folder Arca's own memories live in. */
function MemorySettings({ data, signIn }: { data: DesktopData; signIn: ReturnType<typeof useSignIn> }) {
  const { t } = useLanguage();
  const folder = data.notes?.openFolder;
  const connect = data.localMeetings?.share?.connect;
  return <>
    {data.cloudMemory && (signIn.state.status === "linked"
      ? <CloudSettings key={signIn.state.identity.userId} api={data.cloudMemory} account={signIn.state.identity.userId} />
      : <section className="sa-section">
        <h3>{t("cloudMemory.title")}</h3>
        <PhoneLink signIn={signIn} message={t("cloudMemory.signedOut")} />
      </section>)}
    {data.memoryImport && <section className="swift-profile-section">
      <p className="settings-note">{t("miHint")}</p>
      <MemoryImportPanel api={data.memoryImport} openLink={url => data.openMarkdownLink(url)} />
    </section>}
    {data.gmailMemory && <GmailMemoryPanel api={data.gmailMemory} autoYes={Boolean(data.localMeetings?.autoYes)}
      connect={connect ? async () => data.openMarkdownLink((await connect("GMAIL")).url) : undefined} />}
    {folder && <MemoryFolder openFolder={folder} />}
  </>;
}

function MemoryFolder({ openFolder }: { openFolder: () => Promise<void> }) {
  const { t } = useLanguage();
  const [failed, setFailed] = useState(false);
  return <section className="swift-profile-section">
    <SettingsRow label="~/Documents/Arca/Memory" action={t("settingsMemoryFinder")} onClick={() => {
      setFailed(false);
      void openFolder().catch(() => setFailed(true));
    }} />
    {failed && <p role="alert">{t("loadError")}</p>}
  </section>;
}

function SettingsRow({ label, action, onClick }: { label: string; action: string; onClick: () => void }) {
  return (
    <button type="button" className="settings-row" onClick={onClick}>
      <span>{label}</span><span className="settings-row-action">{action}</span><Icon name="chevron" />
    </button>
  );
}

// This Mac is always here, and GitHub sync only where the host can do it. Everywhere else the
// next real step is the phone: link with Google (the same offer the chat shows), then sign in there.
function Devices({ relay, signIn }: { relay: ReturnType<typeof useRelay> | null; signIn: ReturnType<typeof useSignIn> }) {
  const { t } = useLanguage();
  const { state } = signIn;
  return <>
    <section className="swift-profile-section">
      <p className="settings-device">{t("profileUi.thisMac")}</p>
    </section>
    {relay?.configured ? <RelayAttach relay={relay} />
      : state.status === "linked" ? <section className="swift-profile-section">
        <p className="settings-note">{t("phoneLinkedHint").replace("{email}", state.identity.email)}</p>
      </section>
      : <section className="swift-profile-section"><PhoneLink signIn={signIn} message={t("phoneOfferTitle")} /></section>}
  </>;
}

function PhoneLink({ signIn, message }: { signIn: ReturnType<typeof useSignIn>; message: string }) {
  const { t } = useLanguage();
  const { status } = signIn.state;
  if (status === "loading") return <p className="settings-note" role="status">{t("loading")}</p>;
  const waiting = status === "waiting" || status === "starting" || status === "saving";
  return <>
    <p className="settings-note" role="status">{waiting ? t("phoneOfferWaiting") : message}</p>
    {!waiting && <div><button type="button" className="button" onClick={() => void signIn.start()}>{t("phoneOfferLink")}</button></div>}
  </>;
}

function About({ appInfo }: { appInfo?: DesktopData["appInfo"] }) {
  const { t } = useLanguage();
  return (
    <section className="swift-profile-section">
      <p className="settings-about-name">
        {appInfo ? [`${t("product")} ${appInfo.version}`, appInfo.buildSha, appInfo.buildDate].filter(Boolean).join(" · ") : t("product")}
      </p>
      <details className="licenses">
        <summary>{t("fontLicenses")}</summary>
        <pre>{plusLicense}</pre><pre>{pretendardLicense}</pre>
      </details>
    </section>
  );
}

function LanguageSection() {
  const { t, choice, setChoice } = useLanguage();
  return (
    <section className="swift-profile-section">
      <Select className="swift-profile-picker" label={t("language")} selectedKey={choice} onSelectionChange={(key) => {
        if (key === "system" || key === "ko" || key === "en") setChoice(key);
      }}>
        <SelectItem id="system">{t("languageSystem")}</SelectItem>
        <SelectItem id="ko" lang="ko">{t("languageKorean")}</SelectItem>
        <SelectItem id="en" lang="en">{t("languageEnglish")}</SelectItem>
      </Select>
    </section>
  );
}

const appearanceLabels: Record<Appearance, StringKey> = {
  system: "profileUi.appearanceSystem",
  light: "profileUi.appearanceLight",
  dark: "profileUi.appearanceDark",
};

function AppearanceSection() {
  const { t } = useLanguage();
  const { choice, setChoice } = useAppearance();
  return (
    <section className="swift-profile-section">
      <Select className="swift-profile-picker" label={t("profileUi.appearance")} selectedKey={choice} onSelectionChange={(key) => {
        if (key === "system" || key === "light" || key === "dark") setChoice(key);
      }}>
        {(Object.keys(appearanceLabels) as Appearance[]).map((id) => <SelectItem key={id} id={id}>{t(appearanceLabels[id])}</SelectItem>)}
      </Select>
    </section>
  );
}
