import type { CloudProfile } from "../data/contract";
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

// Swift's My card: the ProfileCardTitle heading over an inset identity block.
// The sign-in states and actions below are the native account behavior.
export function Account({ signIn, relay, cloudProfile }: {
  signIn: ReturnType<typeof useSignIn>; relay: ReturnType<typeof useRelay> | null;
  cloudProfile?: CloudProfile | null;
}) {
  const { t } = useLanguage();
  const { state } = signIn;
  const status = state.status === "idle" ? null : t(statusLabels[state.status]);
  // The saved profile names the card once the cloud has one; until then the
  // account stays the generic me-label.
  const savedName = cloudProfile?.displayName.trim() ?? "";
  const name = savedName !== "" ? savedName : (state.status === "linked" && state.identity.name) || t("me");
  const headline = cloudProfile?.headline.trim() ?? "";
  const company = cloudProfile?.company.trim() ?? "";
  return (
    <section className="swift-profile-card">
      <h2 className="swift-profile-card-title"><Icon name="card" /><span>{t("profileUi.myCard")}</span></h2>
      <div className="swift-profile-inset">
        <div className="swift-profile-inset-identity">
          <span className="swift-profile-avatar swift-profile-avatar--card" aria-hidden="true">{name.trim().charAt(0).toUpperCase()}</span>
          <span className="swift-profile-inset-stack">
            <span className="swift-profile-inset-name">{name}</span>
            {state.status === "linked" && <span className="swift-profile-inset-detail">{state.identity.email}</span>}
            {headline !== "" && <span className="swift-profile-inset-detail">{headline}</span>}
            {company !== "" && <span className="swift-profile-inset-detail">{company}</span>}
          </span>
        </div>
      </div>
      {state.status === "linked" ? (
        <>
          <p className="badge"><Icon name="check" />{t("linked")}</p>
          {signIn.signOutRelayError && <p role="alert">{t("signOutRelayError")}</p>}
          <div className="actions">
            <button type="button" className="button" disabled={relay?.busy} onClick={signIn.signOut}>
              {t(signIn.signOutRelayError ? "retrySignOut" : "signOut")}
            </button>
          </div>
        </>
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
