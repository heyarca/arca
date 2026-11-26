import { errorKind } from "../data/contract";
import type { useSignIn } from "../data/useSignIn";
import type { useRelay } from "../data/useRelay";
import { Icon } from "../components/Icon";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";

const statusLabels = {
  loading: "loading", starting: "opening", waiting: "signInWaiting", saving: "connecting",
  cancelled: "signInCancelled", expired: "signInExpired", error: "signInError", linked: "linked",
  accountChanged: "accountChanged", openBrowser: "openBrowserError",
  retrySignOut: "signOutError", signOutWhileSaving: "signOutWhileSaving",
} satisfies Record<string, StringKey>;

const alertStates = new Set(["error", "accountChanged", "openBrowser", "retrySignOut", "signOutWhileSaving"]);

export function Account({ signIn, relay }: {
  signIn: ReturnType<typeof useSignIn>; relay: ReturnType<typeof useRelay> | null;
}) {
  const { t } = useLanguage();
  const { state } = signIn;
  const status = state.status === "idle" ? null : t(statusLabels[state.status]);
  return (
    <section className="card account-card">
      <div className="card-heading"><Icon name="profile" /><h2>{t("account")}</h2></div>
      {state.status === "linked" ? (
        <div className="account-identity">
          <p className="badge"><Icon name="check" />{t("linked")}</p>
          <dl className="metadata">
            <dt>{t("loggedInAs")}</dt><dd>{state.identity.email}</dd>
          </dl>
          {signIn.signOutRelayError && <p role="alert">{t("signOutRelayError")}</p>}
          <div className="actions">
            <button type="button" className="button" disabled={relay?.busy} onClick={async () => {
              if (errorKind(signIn.signOutRelayError?.error) === "stale" && (!relay || !(await relay.restore()))) return;
              await signIn.signOut();
            }}>{t(signIn.signOutRelayError ? "retrySignOut" : "signOut")}</button>
          </div>
        </div>
      ) : (
        <>
          {status && <p role={alertStates.has(state.status) ? "alert" : "status"}>{status}</p>}
          {signIn.checkFailed && <p role="alert">{t("checkSignInError")}</p>}
          <div className="actions">
            {state.status === "waiting" ? (
              <>
                <button type="button" className="button primary" onClick={signIn.check}>{t("checkAgain")}</button>
                <button type="button" className="button" onClick={signIn.cancel}>{t("cancel")}</button>
              </>
            ) : state.status === "accountChanged" || state.status === "retrySignOut" ? (
              <button type="button" className="button" onClick={signIn.signOut}>
                {t(state.status === "retrySignOut" ? "retrySignOut" : "signOut")}
              </button>
            ) : (
              <button type="button" className="button primary" onClick={signIn.start}
                disabled={state.status === "loading" || state.status === "starting" || state.status === "saving" || state.status === "signOutWhileSaving"}>{t("signIn")}</button>
            )}
          </div>
        </>
      )}
    </section>
  );
}
