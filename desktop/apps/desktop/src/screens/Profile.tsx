import { useState } from "react";
import type { CSSProperties, ReactNode } from "react";
import "../styles/swift-profile.css";
import plusLicense from "../assets/fonts/PlusJakartaSans-OFL.txt?raw";
import pretendardLicense from "../assets/fonts/Pretendard-OFL.txt?raw";
// Template-tinted Swift artwork; ?no-inline keeps the URLs CSP-safe files.
import mailGlyph from "../assets/swift/MacChatMail.svg?no-inline";
import calendarGlyph from "../assets/swift/MacActionsCalendar.svg?no-inline";
import memoryGlyph from "../assets/swift/MacSidebarMemory.svg?no-inline";
import conditionGlyph from "../assets/swift/MacSidebarCondition.svg?no-inline";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { useAppearance } from "../design/appearance";
import type { Appearance } from "../design/appearance";
import type { useRelay } from "../data/useRelay";
import type { useSignIn } from "../data/useSignIn";
import { useLanguage } from "../strings/language";
import type { LanguageChoice, StringKey } from "../strings/catalog";
import { Account } from "./Account";
import { RelayAttach } from "./RelayAttach";

// MacProfileView.swift: centered identity with the Edit capsule over the exact
// three-column board (My card + Settings | Arca + Connected apps | People you
// met + Memory + Condition + Devices), adaptive below the wide breakpoint.
// Values the desktop build has no source for render as em dashes and their
// controls stay disabled with an unavailable tooltip; nothing is simulated.
const UNKNOWN = "—";
const SLACK_GLYPH = "#";

function fill(template: string, values: Record<string, string>) {
  return template.replace(/\{(\w+)\}/g, (whole, key: string) => values[key] ?? whole);
}

// The Swift assets are template images; CSS masks recolor them like the native
// template rendering. ?no-inline keeps the mask source a same-origin file.
function maskImage(url: string): CSSProperties {
  return { WebkitMaskImage: `url(${url})`, maskImage: `url(${url})` };
}

export function Profile({ signIn, relay, initialSection = "profile" }: {
  signIn: ReturnType<typeof useSignIn>;
  relay: ReturnType<typeof useRelay> | null;
  initialSection?: "profile" | "settings";
}) {
  const [section, setSection] = useState(initialSection);
  if (section === "settings") return <SettingsDetail relay={relay} onBack={() => setSection("profile")} />;
  return <ProfileBoard relay={relay} signIn={signIn} onOpenSettings={() => setSection("settings")} />;
}

function ProfileBoard({ signIn, relay, onOpenSettings }: {
  signIn: ReturnType<typeof useSignIn>;
  relay: ReturnType<typeof useRelay> | null;
  onOpenSettings: () => void;
}) {
  const { t } = useLanguage();
  const name = t("me");
  return (
    <div className="swift-profile">
      <h1 className="swift-profile-visually-hidden">{t("profile")}</h1>
      <header className="swift-profile-header">
        <div className="swift-profile-header-wing" aria-hidden="true" />
        <div className="swift-profile-identity">
          <span className="swift-profile-avatar" aria-hidden="true">{name.trim().charAt(0).toUpperCase()}</span>
          <span className="swift-profile-identity-pill">{name}</span>
        </div>
        <div className="swift-profile-header-wing swift-profile-header-wing--end">
          <button type="button" className="swift-profile-edit" disabled title={t("profileUi.unavailable")}>
            {t("profileUi.edit")}
          </button>
        </div>
      </header>
      <div className="swift-profile-board">
        <div className="swift-profile-column">
          <Account signIn={signIn} relay={relay} />
          <SettingsCard onOpen={onOpenSettings} />
        </div>
        <div className="swift-profile-column">
          <GrowthCard />
          <ConnectedAppsCard />
        </div>
        <div className="swift-profile-column">
          <PeopleCard />
          <MemoryCard />
          <ConditionCard />
          <DevicesCard />
        </div>
      </div>
    </div>
  );
}

// Swift settingsCard rows: Language is wired to the settings detail; the rest
// keep their source anatomy but stay disabled with an unknown value.
const unavailableSettings: readonly StringKey[] = [
  "profileUi.notchArca",
  "profileUi.floatingArca",
  "profileUi.autonomy",
  "profileUi.storage",
];

function SettingsCard({ onOpen }: { onOpen: () => void }) {
  const { t, choice } = useLanguage();
  return (
    <section className="swift-profile-card swift-profile-card--list">
      <div className="swift-profile-card-header">
        <h2 className="swift-profile-card-title"><Icon name="settings" /><span>{t("settings")}</span></h2>
        <button type="button" className="swift-profile-kbd" onClick={onOpen} aria-label={t("profileUi.allSettings")}>
          {t("profileUi.settingsShortcut")}
        </button>
      </div>
      <button type="button" className="swift-profile-row" onClick={onOpen}>
        <span className="swift-profile-row-title">{t("language")}</span>
        <span className="swift-profile-row-value">{languageLabel(choice, t)}</span>
        <Icon name="chevron" />
      </button>
      {unavailableSettings.map((key) => (
        <button key={key} type="button" className="swift-profile-row" disabled title={t("profileUi.unavailable")}>
          <span className="swift-profile-row-title">{t(key)}</span>
          <span className="swift-profile-row-value">{UNKNOWN}</span>
          <Icon name="chevron" />
        </button>
      ))}
    </section>
  );
}

// Swift growthCard anatomy: pet, level line, XP track, then Skills/Coats rows.
function GrowthCard() {
  const { t } = useLanguage();
  return (
    <section className="swift-profile-card swift-profile-card--growth">
      <h2 className="swift-profile-card-title"><Icon name="sparkles" /><span>{t("product")}</span></h2>
      <div className="swift-profile-growth">
        <ArcaPet size="card" />
        <div className="swift-profile-growth-level">
          <span className="swift-profile-growth-label">{fill(t("profileUi.level"), { level: UNKNOWN })}</span>
          <span className="swift-profile-progress" aria-hidden="true" />
          <span className="swift-profile-progress-note">
            {fill(t("profileUi.xpToNextLevel"), { into: UNKNOWN, per: UNKNOWN, next: UNKNOWN })}
          </span>
        </div>
      </div>
      <div className="swift-profile-growth-rows">
        <button type="button" className="swift-profile-row" disabled title={t("profileUi.unavailable")}>
          <span className="swift-profile-row-title">{t("profileUi.skills")}</span>
          <span className="swift-profile-row-value">{UNKNOWN}</span>
          <Icon name="chevron" />
        </button>
        <button type="button" className="swift-profile-row" disabled title={t("profileUi.unavailable")}>
          <span className="swift-profile-row-title">{t("profileUi.coats")}</span>
          <span className="swift-profile-row-value">{UNKNOWN}</span>
          <Icon name="chevron" />
        </button>
      </div>
    </section>
  );
}

// Swift connectionsCard rows; connection state has no desktop source, so the
// Connect controls stay disabled and never claim a connection.
function ConnectedAppsCard() {
  const { t } = useLanguage();
  return (
    <section className="swift-profile-card swift-profile-card--list">
      <div className="swift-profile-card-header">
        <h2 className="swift-profile-card-title"><Icon name="link" /><span>{t("profileUi.connectedApps")}</span></h2>
      </div>
      <ConnectorRow icon={<span className="swift-profile-brand" aria-hidden="true" style={maskImage(mailGlyph)} />} label={t("profileUi.gmail")} />
      <ConnectorRow icon={<span className="swift-profile-brand" aria-hidden="true" style={maskImage(calendarGlyph)} />} label={t("profileUi.googleCalendar")} />
      <ConnectorRow icon={<span className="swift-profile-brand-glyph" aria-hidden="true">{SLACK_GLYPH}</span>} label={t("profileUi.slack")} />
    </section>
  );
}

function ConnectorRow({ icon, label }: { icon: ReactNode; label: string }) {
  const { t } = useLanguage();
  return (
    <button type="button" className="swift-profile-row" disabled title={t("profileUi.unavailable")}>
      {icon}
      <span className="swift-profile-row-title">{label}</span>
      <span className="swift-profile-row-value swift-profile-connect">{t("profileUi.connect")}</span>
    </button>
  );
}

// Swift ArcaActionCard: mute caption row over one inset action pill.
function ActionCard({ caption, symbol, children }: { caption: string; symbol: ReactNode; children: ReactNode }) {
  const { t } = useLanguage();
  return (
    <section className="swift-profile-card swift-profile-action">
      <h2 className="swift-profile-action-caption">
        <span className="swift-profile-action-symbol">{symbol}</span>
        <span>{caption}</span>
      </h2>
      <button type="button" className="swift-profile-pill" disabled title={t("profileUi.unavailable")}>
        {children}
      </button>
    </section>
  );
}

function PeopleCard() {
  const { t } = useLanguage();
  // Swift's person.2: two people side by side in the 18pt symbol slot.
  return (
    <ActionCard caption={t("profileUi.peopleYouMet")}
      symbol={<span className="swift-profile-people"><Icon name="profile" /><Icon name="profile" /></span>}>
      <span className="swift-profile-pill-action">{t("profileUi.seeEveryone")}</span>
    </ActionCard>
  );
}

function MemoryCard() {
  const { t } = useLanguage();
  return (
    <ActionCard caption={t("profileUi.memory")}
      symbol={<span className="swift-profile-symbol-asset" aria-hidden="true" style={maskImage(memoryGlyph)} />}>
      <span className="swift-profile-pill-note">{fill(t("profileUi.memoriesCount"), { count: UNKNOWN })}</span>
      <span className="swift-profile-pill-action">{t("profileUi.openTheGraph")}</span>
    </ActionCard>
  );
}

function ConditionCard() {
  const { t } = useLanguage();
  return (
    <ActionCard caption={t("profileUi.condition")}
      symbol={<span className="swift-profile-symbol-asset" aria-hidden="true" style={maskImage(conditionGlyph)} />}>
      <span className="swift-profile-pill-note">{fill(t("profileUi.readiness"), { value: UNKNOWN })}</span>
      <span className="swift-profile-pill-action">{t("profileUi.seeToday")}</span>
    </ActionCard>
  );
}

// Swift devicesCard with the self row only; presence has no desktop source.
function DevicesCard() {
  const { t } = useLanguage();
  return (
    <section className="swift-profile-card swift-profile-devices">
      <h2 className="swift-profile-card-title swift-profile-card-title--mute">
        <Icon name="display" /><span>{t("profileUi.devices")}</span>
      </h2>
      <div className="swift-profile-inset swift-profile-devices-list">
        <div className="swift-profile-device" title={t("profileUi.unavailable")}>
          <span className="swift-profile-device-dot" aria-hidden="true" />
          <span className="swift-profile-row-title">{t("profileUi.thisMac")}</span>
          <span className="swift-profile-inset-value">{UNKNOWN}</span>
        </div>
      </div>
    </section>
  );
}

// MacSettingsPage: Sync (shared attach flow), then Appearance and Language.
function SettingsDetail({ relay, onBack }: {
  relay: ReturnType<typeof useRelay> | null;
  onBack: () => void;
}) {
  const { t } = useLanguage();
  return (
    <div className="swift-profile">
      <header className="swift-profile-detail-header">
        <button type="button" className="swift-profile-back" onClick={onBack} aria-label={t("back")}>
          <Icon name="back" />
        </button>
        <h1 className="swift-profile-detail-title">{t("settings")}</h1>
      </header>
      <div className="swift-profile-detail">
        {relay && <RelayAttach relay={relay} />}
        <AppearanceSection />
        <LanguageSection />
        <details className="licenses">
          <summary>{t("fontLicenses")}</summary>
          <pre>{plusLicense}</pre><pre>{pretendardLicense}</pre>
        </details>
      </div>
    </div>
  );
}

function LanguageSection() {
  const { t, choice, setChoice } = useLanguage();
  return (
    <section className="swift-profile-section">
      <h2 className="swift-profile-section-header">{t("language")}</h2>
      <label className="swift-profile-picker">
        <span>{t("language")}</span>
        <span className="swift-profile-picker-control">
          <select value={choice} onChange={(event) => {
            const value = event.currentTarget.value;
            if (value === "system" || value === "ko" || value === "en") setChoice(value);
          }}>
            <option value="system">{t("languageSystem")}</option>
            <option value="ko" lang="ko">{t("languageKorean")}</option>
            <option value="en" lang="en">{t("languageEnglish")}</option>
          </select>
          <span className="swift-profile-picker-arrow" aria-hidden="true"><Icon name="chevron" /></span>
        </span>
      </label>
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
      <h2 className="swift-profile-section-header">{t("profileUi.appearance")}</h2>
      <label className="swift-profile-picker">
        <span>{t("profileUi.appearance")}</span>
        <span className="swift-profile-picker-control">
          <select value={choice} onChange={(event) => {
            const value = event.currentTarget.value;
            if (value === "system" || value === "light" || value === "dark") setChoice(value);
          }}>
            <option value="system">{t(appearanceLabels.system)}</option>
            <option value="light">{t(appearanceLabels.light)}</option>
            <option value="dark">{t(appearanceLabels.dark)}</option>
          </select>
          <span className="swift-profile-picker-arrow" aria-hidden="true"><Icon name="chevron" /></span>
        </span>
      </label>
    </section>
  );
}

function languageLabel(choice: LanguageChoice, t: (key: StringKey) => string) {
  if (choice === "ko") return t("languageKorean");
  if (choice === "en") return t("languageEnglish");
  return t("languageSystem");
}
