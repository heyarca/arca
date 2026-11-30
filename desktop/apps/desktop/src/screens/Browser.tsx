import { useState } from "react";
import { Icon } from "../components/Icon";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { browserData, browserIssue } from "../data/browser";
import type { BrowserData } from "../data/browser";
import "../styles/browser.css";

const RECENT_LIMIT = 8;

// The launcher only accepts what the browser_open_url command accepts;
// the command repeats the strict https check on the native side.
function httpsAddress(address: string): string | null {
  let url: URL;
  try {
    url = new URL(address.trim());
  } catch {
    return null;
  }
  return url.protocol === "https:" && url.hostname !== "" ? url.toString() : null;
}

export function Browser({ data = browserData }: { data?: BrowserData }) {
  const { t } = useLanguage();
  const [address, setAddress] = useState("");
  const [recent, setRecent] = useState<string[]>([]);
  const [trail, setTrail] = useState<string[]>([]);
  const [position, setPosition] = useState(-1);
  const [pending, setPending] = useState(false);
  const [issue, setIssue] = useState<StringKey | null>(null);

  async function open(target: string, record = true) {
    const canonical = httpsAddress(target);
    if (canonical === null) {
      setIssue("browserUi.invalidAddress");
      return;
    }
    setIssue(null);
    setPending(true);
    try {
      await data.openUrl(canonical);
      setRecent((list) => [canonical, ...list.filter((item) => item !== canonical)].slice(0, RECENT_LIMIT));
      setAddress(canonical);
      if (record) {
        const next = [...trail.slice(0, position + 1), canonical];
        setTrail(next);
        setPosition(next.length - 1);
      }
    } catch (error) {
      setIssue(browserIssue(error));
    } finally {
      setPending(false);
    }
  }

  function go(step: -1 | 1) {
    const next = position + step;
    const target = trail[next];
    if (target === undefined) return;
    setPosition(next);
    void open(target, false);
  }

  const canBack = position > 0;
  const canForward = position >= 0 && position < trail.length - 1;
  const secure = httpsAddress(address) !== null;
  return (
    <div className="browser-screen">
      <header className="browser-toolbar">
        <button type="button" className="icon-button" aria-label={t("browserUi.back")}
          disabled={!canBack || pending} onClick={() => go(-1)}><Icon name="back" /></button>
        <button type="button" className="icon-button" aria-label={t("browserUi.forward")}
          disabled={!canForward || pending} onClick={() => go(1)}><Icon name="chevron" /></button>
        <form className="browser-address" role="search"
          onSubmit={(event) => { event.preventDefault(); void open(address); }}>
          <Icon name={secure ? "link" : "globe"} />
          <input value={address} onChange={(event) => setAddress(event.target.value)}
            placeholder={t("browserUi.addressPlaceholder")} aria-label={t("browserUi.addressPlaceholder")}
            spellCheck={false} autoCapitalize="off" autoComplete="off" autoCorrect="off" />
          <button type="submit" className="button primary" disabled={pending || address.trim() === ""}>
            {t("browserUi.go")}
          </button>
        </form>
      </header>
      {pending && <p className="notice" role="status">{t("browserUi.opening")}</p>}
      {issue !== null && <p className="notice" role="alert">{t(issue)}</p>}
      <section className="browser-recent" aria-label={t("browserUi.recent")}>
        <h2>{t("browserUi.recent")}</h2>
        {recent.length === 0 ? <p className="browser-recent-empty">{t("browserUi.recentEmpty")}</p> : (
          <ul className="action-list">
            {recent.map((url) => (
              <li key={url}>
                <button type="button" className="list-button" disabled={pending} onClick={() => void open(url, false)}>
                  <span className="browser-recent-url">{url}</span>
                  <Icon name="chevron" />
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
