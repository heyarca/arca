import { useEffect, useState } from "react";
import plusLicense from "../assets/fonts/PlusJakartaSans-OFL.txt?raw";
import pretendardLicense from "../assets/fonts/Pretendard-OFL.txt?raw";
import { Icon } from "../components/Icon";
import type { DesktopData, NowCard, Person } from "../data/contract";
import type { useRelay } from "../data/useRelay";
import type { useSignIn } from "../data/useSignIn";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import { Account } from "./Account";
import { RelayAttach } from "./RelayAttach";

export function Profile({ data, signIn, relay }: {
  data: DesktopData;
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
            <Account data={data} signIn={signIn} relay={relay} />
            {relay && <RelayAttach relay={relay} />}
          </div>
          <div className="profile-column">
            {relay && <AccountOverview data={data} />}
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

function AccountOverview({ data }: { data: DesktopData }) {
  const { t, lang } = useLanguage();
  const [now, setNow] = useState<NowCard | null>(null);
  const [people, setPeople] = useState<Person[] | "error" | null>(null);
  useEffect(() => {
    let current = true;
    void data.getNow().then((value) => { if (current) setNow(value); }, () => { if (current) setNow(null); });
    void data.listPeople().then((value) => { if (current) setPeople(value); }, () => { if (current) setPeople("error"); });
    return () => { current = false; };
  }, [data]);

  return (
    <>
      {now && <section className="card">
        <div className="card-heading"><Icon name="now" /><h2>{t("now")}</h2></div>
        <h3>{now.title}</h3><p>{now.subtitle}</p>
        {now.dueAt && <time className="muted" dateTime={now.dueAt}>{dateAndTime(now.dueAt, lang)}</time>}
      </section>}
      <section className="card">
        <div className="card-heading"><Icon name="people" /><h2>{t("people")}</h2></div>
        {people === null ? <p>{t("loading")}</p>
          : people === "error" ? <p>{t("peopleError")}</p>
          : people.length === 0 ? <p>{t("noPeople")}</p>
          : <ul className="action-list people-list">
            {people.map(({ id, name, company, role }) => (
              <li key={id}>
                <strong>{name}</strong>
                {company && <span className="muted">{company}</span>}
                {role && <span className="muted">{role}</span>}
              </li>
            ))}
          </ul>}
      </section>
    </>
  );
}
