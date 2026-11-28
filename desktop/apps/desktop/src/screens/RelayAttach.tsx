import { Icon } from "../components/Icon";
import { errorKind } from "../data/contract";
import type { useRelay } from "../data/useRelay";
import { useLanguage } from "../strings/language";
import { useRelayNotice } from "./RelayNotice";

export function RelayAttach({ relay }: { relay: ReturnType<typeof useRelay> }) {
  return (
    <section className="card">
      <RelayHeading />
      <AttachContent relay={relay} />
    </section>
  );
}

function RelayHeading() {
  const { t } = useLanguage();
  return <div className="card-heading"><Icon name="sync" /><h2>{t("sync")}</h2></div>;
}

function AttachContent({ relay }: { relay: ReturnType<typeof useRelay> }) {
  const { t } = useLanguage();
  const { state, busy, issue, configured, stale } = relay;
  const notice = useRelayNotice(issue ?? { kind: "stale" });
  if (!configured || errorKind(issue) === "notConfigured") return <p role="status">{t("relayNotConfigured")}</p>;
  if (state === null) {
    if (busy || (issue === null && !stale)) return <p role="status">{t("loading")}</p>;
    return (
      <>
        <p className="notice" role="alert">{notice}</p>
        <div className="actions">
          <button type="button" className="button" onClick={relay.restore}>{t("refreshRelay")}</button>
          <button type="button" className="button" onClick={relay.start}>{t("reconnect")}</button>
        </div>
      </>
    );
  }
  const status = issue !== null && <p className="notice" role="alert">{notice}</p>;
  switch (state.status) {
    case "needsAuthorization": return (
      <>
        {status}
        <h3>{t("syncOffer")}</h3><p>{t("syncReadOnly")}</p>
        <button type="button" className="button primary" onClick={relay.start} disabled={busy}>
          {t(errorKind(issue) === "deviceFlowExpired" || errorKind(issue) === "deviceFlowDenied" ? "reconnect" : "continueWithGithub")}
        </button>
      </>
    );
    case "authorizing": return (
      <>
        {status}
        <h3>{t("approveOnGithub")}</h3>
        <p>{state.authorization.verificationUrl}</p>
        <p className="user-code"><code>{state.authorization.userCode}</code></p>
        <div className="actions">
          <button type="button" className="button primary" onClick={relay.open} disabled={busy}>{t("openGithub")}</button>
          {issue !== null && <button type="button" className="button" onClick={relay.resumePoll} disabled={busy}>{t("checkAgain")}</button>}
          <button type="button" className="button" onClick={relay.cancel} disabled={busy}>{t("cancel")}</button>
        </div>
      </>
    );
    case "listing": return (
      <>
        <h3>{t("chooseRepo")}</h3>
        <dl className="metadata"><dt>{t("github")}</dt><dd>{state.account.login}</dd></dl>
        {issue === null ? <p role="status">{t("loading")}</p> : <>
          {status}
          <button type="button" className="button" onClick={relay.refresh} disabled={busy}>{t("refreshList")}</button>
        </>}
      </>
    );
    case "choose": return (
      <>
        {status}
        <h3>{t("chooseRepo")}</h3>
        <dl className="metadata"><dt>{t("github")}</dt><dd>{state.account.login}</dd></dl>
        <ul className="action-list">
          {state.repositories.map((repo) => (
            <li key={repo.fullName}>
              <button type="button" className="list-button" onClick={() => relay.choose(repo)} disabled={busy}>
                <span>{repo.fullName}</span>
                <span className="badge">{t("privateRepo")}</span>
                <Icon name="chevron" />
              </button>
            </li>
          ))}
        </ul>
        <button type="button" className="button" onClick={relay.refresh} disabled={busy}>{t("refreshList")}</button>
      </>
    );
    case "confirm": return (
      <>
        {status}
        <h3>{t("repoConfirmation")}</h3>
        <RepoIdentity login={state.account.login} repository={state.repository.fullName} />
        <p>{t("syncReadOnly")}</p>
        <div className="actions">
          <button type="button" className="button primary" onClick={relay.confirm} disabled={busy}>{t("connectRepo")}</button>
          <button type="button" className="button" onClick={relay.back} disabled={busy}>{t("back")}</button>
        </div>
      </>
    );
    case "attached": return (
      <>
        {status}
        <p className="badge" role="status"><Icon name="check" />{t("syncOn")}</p>
        <RepoIdentity login={state.connection.account.login} repository={state.connection.repository.fullName} />
        <button type="button" className="button" onClick={relay.disconnect} disabled={busy}>{t("disconnectRelay")}</button>
      </>
    );
  }
}

function RepoIdentity({ login, repository }: { login: string; repository: string }) {
  const { t } = useLanguage();
  return (
    <dl className="metadata">
      <dt>{t("github")}</dt><dd>{login}</dd>
      <dt>{t("privateRepo")}</dt><dd>{repository}</dd>
    </dl>
  );
}
