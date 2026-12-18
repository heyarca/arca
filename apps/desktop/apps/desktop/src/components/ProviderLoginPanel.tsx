import { useEffect, useState } from "react";
import type { ProviderLoginState } from "../data/contract";
import { loginActive, type ProviderLogin } from "../data/providerLogin";
import { useLanguage } from "../strings/language";
import "../styles/login-panel.css";

/** The one place a sign-in shows its state: starting, code on screen, checking, and every way it ends. */
export function ProviderLoginPanel({ login, name, onRetry, onOpenLink, onInstall }: {
  login: ProviderLogin; name: string;
  /** Starts the sign-in again for the same provider. */
  onRetry: () => void;
  /** Opens a link in the system browser. */
  onOpenLink: (url: string) => void | Promise<void>;
  onInstall?: () => void;
}) {
  const { t } = useLanguage();
  const state = login.state;
  const [copied, setCopied] = useState<"code" | "link" | null>(null);
  const [pasted, setPasted] = useState("");
  const [rejected, setRejected] = useState(false);
  useEffect(() => { if (!copied) return; const timer = setTimeout(() => setCopied(null), 1800); return () => clearTimeout(timer); }, [copied]);
  useEffect(() => { setPasted(""); setRejected(false); }, [state?.id]);
  if (!state) return null;
  const say = (key: Parameters<typeof t>[0]) => t(key).replace("{name}", name);
  const copy = (text: string, what: "code" | "link") => { void navigator.clipboard.writeText(text).then(() => setCopied(what), () => undefined); };
  const url = state.url;
  const active = loginActive(state);
  return <div className="login-panel" role="group" aria-label={say("loginTitle")} data-phase={state.phase}>
    {state.phase === "starting" && <p className="login-line" role="status"><span className="login-spinner" aria-hidden />{say("loginStarting")}</p>}
    {state.phase === "downloading" && <p className="login-line" role="status"><span className="login-spinner" aria-hidden />
      {state.downloadPercent === 100 ? t("loginInstallingCodex") : t("loginDownloadingCodex").replace("{percent}", String(state.downloadPercent ?? 0))}
    </p>}
    {state.phase === "waiting" && <>
      {state.code ? <>
        <p className="login-line" role="status">{say("loginSteps")}</p>
        <div className="login-code-row">
          <code className="login-code" aria-label={t("loginCode")}>{state.code}</code>
          <button type="button" className="login-button" onClick={() => copy(state.code!, "code")}>{copied === "code" ? t("copied") : t("loginCopyCode")}</button>
        </div>
        <p className="login-hint">{t("loginCodeValid")}</p>
      </> : <p className="login-line" role="status"><span className="login-spinner" aria-hidden />{say(state.acceptsCode ? "loginStepsClaude" : "loginSteps")}</p>}
      {state.acceptsCode && <form className="login-paste" onSubmit={event => {
        event.preventDefault();
        if (!pasted.trim()) return;
        void login.submitCode(pasted).then(ok => { setRejected(!ok); if (ok) setPasted(""); });
      }}>
        <input value={pasted} onChange={event => { setPasted(event.target.value); setRejected(false); }} autoComplete="off" spellCheck={false}
          aria-label={t("loginPasteLabel")} placeholder={t("loginPasteLabel")} aria-invalid={rejected || undefined} />
        <button type="submit" className="login-button" disabled={!pasted.trim()}>{t("loginPasteSubmit")}</button>
        {rejected && <span role="alert" className="login-hint">{t("loginPasteRejected")}</span>}
      </form>}
      <div className="login-actions">
        {url && <button type="button" className="login-button" onClick={() => void onOpenLink(url)}>{t("loginOpenBrowser")}</button>}
        {url && state.acceptsCode && <button type="button" className="text-button" onClick={() => copy(url, "link")}>{copied === "link" ? t("copied") : t("loginCopyLink")}</button>}
        <button type="button" className="text-button" onClick={() => void login.cancel()}>{t("cancel")}</button>
      </div>
    </>}
    {state.phase === "verifying" && <>
      <p className="login-line" role="status"><span className="login-spinner" aria-hidden />{say("loginVerifying")}</p>
      <div className="login-actions"><button type="button" className="text-button" onClick={() => void login.cancel()}>{t("cancel")}</button></div>
    </>}
    {(state.phase === "starting" || state.phase === "downloading") && <div className="login-actions"><button type="button" className="text-button" onClick={() => void login.cancel()}>{t("cancel")}</button></div>}
    {state.phase === "succeeded" && <p className="login-line login-ok" role="status">{say("loginSucceeded")}</p>}
    {!active && state.phase !== "succeeded" && <Ended state={state} name={name} onRetry={onRetry} onInstall={onInstall} onDismiss={login.dismiss} />}
  </div>;
}

function Ended({ state, name, onRetry, onInstall, onDismiss }: { state: ProviderLoginState; name: string; onRetry: () => void; onInstall?: () => void; onDismiss: () => void }) {
  const { t } = useLanguage();
  const say = (key: Parameters<typeof t>[0]) => t(key).replace("{name}", name);
  const notInstalled = state.phase === "failed" && state.reason === "notInstalled";
  const line = state.phase === "cancelled" ? "loginCancelled" : state.phase === "timedOut" ? "loginTimedOut"
    : state.reason === "notInstalled" ? "loginNotInstalled" : state.reason === "notSignedIn" ? "loginNotSignedIn"
      : state.reason === "unsupported" ? "loginUnsupported"
        : state.reason === "downloadFailed" ? "loginCodexDownloadFailed"
          : state.reason === "verificationFailed" ? "loginCodexVerificationFailed"
            : state.reason === "installFailed" ? "loginCodexInstallFailed" : "loginFailed";
  return <>
    <p className="login-line" role={state.phase === "failed" ? "alert" : "status"}>{say(line)}</p>
    <div className="login-actions">
      {notInstalled && onInstall ? <button type="button" className="login-button" onClick={onInstall}>{t("aiInstall")}</button>
        : state.reason !== "unsupported" && <button type="button" className="login-button" onClick={onRetry}>{t(state.phase === "cancelled" ? "loginRetryCancelled" : "loginRetry")}</button>}
      <button type="button" className="text-button" onClick={onDismiss}>{t("loginClose")}</button>
    </div>
    {state.detail && <details className="login-details"><summary>{t("loginDetails")}</summary><pre>{state.detail}</pre></details>}
  </>;
}
