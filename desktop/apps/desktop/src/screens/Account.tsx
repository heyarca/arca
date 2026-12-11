import { useEffect, useRef, useState } from "react";
import type { CloudProfile, DesktopData } from "../data/contract";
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
// The sign-in states and actions below are the native account behavior, plus
// the Electron profile editor: the cloud row loads first, and only a loaded
// row can be edited, so a failed load can never save blanks over it.
export function Account({ signIn, relay, cloudProfile, saveCloudProfile, onProfileSaved }: {
  signIn: ReturnType<typeof useSignIn>; relay: ReturnType<typeof useRelay> | null;
  cloudProfile?: CloudProfile | null;
  saveCloudProfile?: DesktopData["saveCloudProfile"];
  /** Reloads the saved row so the card shows the server-confirmed values. */
  onProfileSaved?: () => void;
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
  const identity = state.status === "linked" ? state.identity : null;
  const owner = identity ? `${identity.userId}:${identity.organizationId}` : null;
  const ownerRef = useRef(owner);
  ownerRef.current = owner;
  const [fields, setFields] = useState<ProfileFields | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveFailed, setSaveFailed] = useState(false);
  // An account switch leaves nothing behind: the editor and its unsaved edits
  // close, and a reply the old account is waiting for never lands.
  useEffect(() => {
    setFields(null);
    setSaving(false);
    setSaveFailed(false);
  }, [owner]);
  const editable = state.status === "linked" && cloudProfile !== null && cloudProfile !== undefined && saveCloudProfile !== undefined;

  async function save() {
    if (!fields || !cloudProfile || !saveCloudProfile) return;
    const editingOwner = ownerRef.current;
    setSaving(true);
    setSaveFailed(false);
    try {
      // The PUT returns the whole saved row; the reload below brings it into
      // the card, so the editor closes instead of showing its own guess.
      await saveCloudProfile({ ...cloudProfile, displayName: fields.displayName, headline: fields.headline, company: fields.company });
      // A reply of a superseded owner never lands: another account is signed in.
      if (ownerRef.current !== editingOwner) return;
      setSaving(false);
      setFields(null);
      onProfileSaved?.();
    } catch {
      if (ownerRef.current === editingOwner) {
        setSaving(false);
        setSaveFailed(true);
      }
    }
  }

  return (
    <section className="swift-profile-card">
      <h2 className="swift-profile-card-title"><Icon name="card" /><span>{t("profileUi.myCard")}</span></h2>
      <div className="swift-profile-inset">
        <div className="swift-profile-inset-identity">
          <span className="swift-profile-avatar swift-profile-avatar--card" aria-hidden="true">{name.trim().charAt(0).toUpperCase()}</span>
          <span className="swift-profile-inset-stack">
            <span className="swift-profile-inset-name">{name}</span>
            {identity && <span className="swift-profile-inset-detail">{identity.email}</span>}
            {headline !== "" && <span className="swift-profile-inset-detail">{headline}</span>}
            {company !== "" && <span className="swift-profile-inset-detail">{company}</span>}
          </span>
        </div>
      </div>
      {state.status === "linked" ? (
        <>
          <p className="badge"><Icon name="check" />{t("linked")}</p>
          {signIn.signOutRelayError && <p role="alert">{t("signOutRelayError")}</p>}
          {editable && fields === null && (
            <div className="actions">
              <button type="button" className="button" onClick={() => {
                setSaveFailed(false);
                setFields({ displayName: cloudProfile!.displayName, headline: cloudProfile!.headline, company: cloudProfile!.company });
              }}>{t("profileUi.editProfile")}</button>
            </div>
          )}
          {fields !== null && (
            <form className="swift-profile-section profile-editor" onSubmit={(event) => { event.preventDefault(); void save(); }}>
              <label className="profile-editor-field">
                <span>{t("profileUi.profileName")}</span>
                <input value={fields.displayName} maxLength={120} autoComplete="name"
                  onChange={event => setFields({ ...fields, displayName: event.currentTarget.value })} />
              </label>
              <label className="profile-editor-field">
                <span>{t("profileUi.profileHeadline")}</span>
                <input value={fields.headline} maxLength={200}
                  onChange={event => setFields({ ...fields, headline: event.currentTarget.value })} />
              </label>
              <label className="profile-editor-field">
                <span>{t("profileUi.profileCompany")}</span>
                <input value={fields.company} maxLength={120}
                  onChange={event => setFields({ ...fields, company: event.currentTarget.value })} />
              </label>
              {saveFailed && <p role="alert">{t("profileUi.profileSaveFailed")}</p>}
              <div className="actions">
                <button type="submit" className="button primary" disabled={saving}>{t("saSave")}</button>
                <button type="button" className="button" disabled={saving} onClick={() => setFields(null)}>{t("cancel")}</button>
              </div>
            </form>
          )}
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

/// The three fields the cloud profile editor owns; the rest of the row is carried through.
type ProfileFields = { displayName: string; headline: string; company: string };
