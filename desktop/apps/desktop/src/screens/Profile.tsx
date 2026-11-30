import { useState } from "react";
import "../styles/swift-profile.css";
import plusLicense from "../assets/fonts/PlusJakartaSans-OFL.txt?raw";
import pretendardLicense from "../assets/fonts/Pretendard-OFL.txt?raw";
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

// MacProfileView.swift: a centered identity header over a card board that is
// 394/394/342 columns with 12pt gaps on wide panes and adaptive below. Only
// settings with a real desktop backend are interactive; Swift-only rows say so.
export function Profile({ signIn, relay, initialSection = "profile" }: {
  signIn: ReturnType<typeof useSignIn>;
  relay: ReturnType<typeof useRelay> | null;
  initialSection?: "profile" | "settings";
}) {
  const [section, setSection] = useState(initialSection);
  if (section === "settings") return <SettingsDetail onBack={() => setSection("profile")} />;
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
        <div className="swift-profile-identity">
          <span className="swift-profile-avatar" aria-hidden="true">{name.trim().charAt(0).toUpperCase()}</span>
          <span className="swift-profile-identity-pill">{name}</span>
        </div>
      </header>
      <div className="swift-profile-board">
        <div className="swift-profile-column">
          <Account signIn={signIn} relay={relay} />
          <SettingsCard onOpen={onOpenSettings} />
        </div>
        <div className="swift-profile-column">
          <CompanionCard />
          {relay && <RelayAttach relay={relay} />}
        </div>
        <div className="swift-profile-column">
          <ThisMacCard />
        </div>
      </div>
      <details className="licenses">
        <summary>{t("fontLicenses")}</summary>
        <pre>{plusLicense}</pre><pre>{pretendardLicense}</pre>
      </details>
    </div>
  );
}

// Swift settingsCard rows: Language is real here; the rest exist only in the
// Mac app and are listed as explicitly unavailable instead of fake controls.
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
        <button type="button" className="swift-profile-kbd" onClick={onOpen} aria-label={t("profileUi.allSettings")}>{t("profileUi.settingsShortcut")}</button>
      </div>
      <button type="button" className="swift-profile-row" onClick={onOpen}>
        <span className="swift-profile-row-title">{t("language")}</span>
        <span className="swift-profile-row-value">{languageLabel(choice, t)}</span>
        <Icon name="chevron" />
      </button>
      {unavailableSettings.map((key) => (
        <div key={key} className="swift-profile-row" data-unavailable="true">
          <span className="swift-profile-row-title">{t(key)}</span>
          <span className="swift-profile-row-value">{t("profileUi.unavailable")}</span>
        </div>
      ))}
    </section>
  );
}

function CompanionCard() {
  const { t } = useLanguage();
  return (
    <section className="swift-profile-card">
      <h2 className="swift-profile-card-title"><Icon name="sparkles" /><span>{t("product")}</span></h2>
      <div className="swift-profile-companion"><ArcaPet size="card" /></div>
    </section>
  );
}

// This Mac explains the storage model. Recordings never leave the device and
// the synced library is read-only, so there are no disk metrics to show.
function ThisMacCard() {
  const { t } = useLanguage();
  return (
    <section className="swift-profile-card">
      <h2 className="swift-profile-card-title swift-profile-card-title--mute"><Icon name="display" /><span>{t("profileUi.thisMac")}</span></h2>
      <div className="swift-profile-inset">
        <div className="swift-profile-inset-row">
          <span className="swift-profile-row-title">{t("profileUi.localRecordings")}</span>
          <span className="swift-profile-inset-value">{t("profileUi.localOnly")}</span>
        </div>
        <div className="swift-profile-inset-row">
          <span className="swift-profile-row-title">{t("profileUi.syncedLibrary")}</span>
          <span className="swift-profile-inset-value">{t("profileUi.readOnly")}</span>
        </div>
      </div>
      <p className="swift-profile-note">{t("syncReadOnly")}</p>
    </section>
  );
}

// MacSettingsPage: a 760pt column of surface sections behind a back header.
function SettingsDetail({ onBack }: { onBack: () => void }) {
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
        <LanguageSection />
        <AppearanceSection />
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
