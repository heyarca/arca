import { APPS, type ConnectionsData } from "../../data/connections";
import { useLanguage } from "../../strings/language";
import { ConnectionCard } from "./ConnectionCard";
import { words } from "./words";

/** Settings → Connections: every app Arca can read, with the account name and Disconnect. */
export function ConnectionsPage({ api, openLink, focusApp }: { api: ConnectionsData; openLink: (url: string) => Promise<void>; focusApp?: () => Promise<void> }) {
  const { lang } = useLanguage();
  const text = words[lang];
  return <section className="connections-page" aria-label={text.title}>
    <p>{text.intro}</p>
    <p>{text.nothingElse}</p>
    <ul className="connections-list">{APPS.map(app => <li key={app}><ConnectionCard api={api} app={app} openLink={openLink} focusApp={focusApp} /></li>)}</ul>
  </section>;
}
