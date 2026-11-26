import { Icon } from "../components/Icon";
import type { AttachRefusal } from "../data/contract";
import type { useRelay } from "../data/useRelay";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

export const refusalLabels = {
  wrongAccount: "wrongAccount", publicRepository: "publicRepoNotAllowed", revoked: "revoked",
} satisfies Record<AttachRefusal, StringKey>;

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
  const { state, busy } = relay;
  switch (state.status) {
    case "loading": return <p role="status">{t("loading")}</p>;
    case "needsAuthorization": return (
      <>
        <h3>{t("syncOffer")}</h3><p>{t("syncReadOnly")}</p>
        <button type="button" className="button primary" onClick={relay.start} disabled={busy}>{t("continueWithGithub")}</button>
      </>
    );
    case "authorizing": return (
      <>
        <h3>{t("approveOnGithub")}</h3>
        <p className="user-code"><code>{state.authorization.userCode}</code></p>
        <div className="actions">
          <button type="button" className="button primary" onClick={relay.open} disabled={busy}>{t("openGithub")}</button>
          <button type="button" className="button" onClick={relay.cancel} disabled={busy}>{t("cancel")}</button>
        </div>
      </>
    );
    case "choose": return (
      <>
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
        <p className="badge" role="status"><Icon name="check" />{t("syncOn")}</p>
        <RepoIdentity login={state.connection.account.login} repository={state.connection.repository.fullName} />
      </>
    );
    case "refused": return (
      <>
        <p className="notice" role="alert">{t(refusalLabels[state.reason])}</p>
        <button type="button" className="button" onClick={relay.start} disabled={busy}>{t("reconnect")}</button>
      </>
    );
    case "error": return (
      <>
        <p className="notice" role="alert">{t("syncError")}</p>
        <button type="button" className="button" onClick={relay.start} disabled={busy}>{t("tryAgain")}</button>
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
