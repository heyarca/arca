import plusLicense from "../assets/fonts/PlusJakartaSans-OFL.txt?raw";
import pretendardLicense from "../assets/fonts/Pretendard-OFL.txt?raw";
import type { useRelay } from "../data/useRelay";
import type { useSignIn } from "../data/useSignIn";
import { useLanguage } from "../strings/language";
import { Account } from "./Account";
import { RelayAttach } from "./RelayAttach";

export function Profile({ signIn, relay }: {
  signIn: ReturnType<typeof useSignIn>;
  relay: ReturnType<typeof useRelay> | null;
}) {
  const { t, choice, setChoice } = useLanguage();
  return (
    <>
      <header className="pane-header"><h1>{t("profile")}</h1></header>
      <div className="profile-content">
        <div className="profile-grid">
          <div className="profile-column">
            <Account signIn={signIn} relay={relay} />
            {relay && <RelayAttach relay={relay} />}
          </div>
          <div className="profile-column">
            <section className="card settings-card">
              <div className="card-heading"><h2>{t("settings")}</h2></div>
              <label className="language-setting">
                <span>{t("language")}</span>
                <select value={choice} onChange={(event) => {
                  const value = event.currentTarget.value;
                  if (value === "system" || value === "ko" || value === "en") setChoice(value);
                }}>
                  <option value="system">{t("languageSystem")}</option>
                  <option value="ko" lang="ko">{t("languageKorean")}</option>
                  <option value="en" lang="en">{t("languageEnglish")}</option>
                </select>
              </label>
            </section>
          </div>
        </div>
        <details className="licenses">
          <summary>{t("fontLicenses")}</summary>
          <pre>{plusLicense}</pre><pre>{pretendardLicense}</pre>
        </details>
      </div>
    </>
  );
}
