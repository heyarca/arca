import { useEffect, useState } from "react";
import type { ChatProvider, DesktopData } from "../../data/contract";
import type { EnvironmentVariable, ProviderInstance, ProviderInstancePatch } from "../../data/admin";
import { IN_APP_LOGIN_DRIVERS } from "../../data/contract";
import { reasonOf } from "../../data/useLoad";
import { useLanguage } from "../../strings/language";
import "../../styles/settings-admin.css";

const ARGS_HINT = "--chrome";

/** The folder that holds this account's sign-in: Claude's config folder, or Codex's own home. */
const accountFolder = (i: ProviderInstance) => i.driver === "codex" ? i.shadowHomePath : i.homePath;
const SECOND_ACCOUNT_DRIVERS = ["codex", "claudeAgent"];

/**
 * Everything about one provider a person may change after it is connected: turn it off, sign out,
 * update or remove the CLI, and its own settings (program, folder, extra arguments, models and
 * variables). Opened from the provider's row; nothing here runs until a button is pressed.
 */
export function ProviderManage({ data, provider, onChanged, onSignIn }: {
  data: DesktopData; provider: ChatProvider;
  /** The list should be read again (something changed). */
  onChanged: () => void;
  /** Sign this instance in again with the in-app flow (a second account passes its folder). */
  onSignIn: (provider: ChatProvider, home?: string) => void;
}) {
  const { t } = useLanguage();
  const admin = data.admin!;
  const [instance, setInstance] = useState<ProviderInstance>();
  const [draft, setDraft] = useState<ProviderInstancePatch>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string }>();
  const [confirm, setConfirm] = useState<"signOut" | "uninstall" | "remove" | null>(null);
  const driver = provider.driver ?? provider.id;
  useEffect(() => {
    let current = true;
    void admin.instance(provider.id).then(next => { if (current) setInstance(next); }, () => { if (current) setMessage({ ok: false, text: t("loadError") }); });
    return () => { current = false; };
  }, [admin, provider.id, t]);
  if (!instance) return <p className="sa-note" role="status">{message ? message.text : t("loading")}</p>;
  const value = <K extends keyof ProviderInstancePatch>(key: K) => (key in draft ? draft[key] : instance[key as keyof ProviderInstance]) as ProviderInstance[K & keyof ProviderInstance];
  const set = (patch: ProviderInstancePatch) => setDraft({ ...draft, ...patch });
  const homeKey = driver === "codex" ? "shadowHomePath" : "homePath";
  const folder = accountFolder(instance);
  const second = provider.id !== driver;
  const run = async (name: string, work: () => Promise<unknown>, done: string) => {
    setBusy(name); setMessage(undefined);
    try { await work(); setMessage({ ok: true, text: done }); onChanged(); }
    catch (error) { setMessage({ ok: false, text: reasonOf(error) ?? t("saActionFailed") }); }
    finally { setBusy(null); setConfirm(null); }
  };
  const env = (value("environment") as EnvironmentVariable[] | undefined) ?? [];
  const dirty = Object.keys(draft).length > 0;
  const canSignOut = IN_APP_LOGIN_DRIVERS.includes(driver) && !!data.providerLogin?.signOut;
  return <div className="sa-editor">
    <div className="sa-actions">
      <button type="button" className="button" disabled={busy !== null} onClick={() => void run("toggle", () => data.providerAction!(provider.id, instance.enabled ? "disable" : "enable"), instance.enabled ? t("saTurnedOff") : t("saTurnedOn")).then(() => admin.instance(provider.id).then(setInstance))}>
        {t(instance.enabled ? "saTurnOff" : "saTurnOn")}</button>
      {provider.authStatus === "authenticated" && (canSignOut || !IN_APP_LOGIN_DRIVERS.includes(driver)) && (confirm === "signOut"
        ? <><button type="button" className="button danger" disabled={busy !== null} onClick={() => void run("signOut", async () => {
          if (canSignOut) { if (!(await data.providerLogin!.signOut!(driver, folder ?? undefined))) throw new Error(); await data.providerAction?.(provider.id, "refresh", { models: true }); }
          else await data.providerAction!(provider.id, "logout");
        }, t("saSignedOut"))}>{t("saSignOutConfirm")}</button><button type="button" className="button" onClick={() => setConfirm(null)}>{t("cancel")}</button></>
        : <button type="button" className="button" disabled={busy !== null} onClick={() => setConfirm("signOut")}>{t("saSignOut")}</button>)}
      {provider.update && <button type="button" className="button" disabled={busy !== null} onClick={() => void run("update", () => data.providerAction!(provider.id, "update"), t("saUpdateStarted"))}>
        {t(provider.update.latest ? "saUpdateTo" : "saUpdateCli").replace("{version}", provider.update.latest ?? "")}</button>}
      {instance.managed && (confirm === "uninstall"
        ? <><button type="button" className="button danger" disabled={busy !== null} onClick={() => void run("uninstall", () => data.providerAction!(provider.id, "uninstall"), t("saUninstalled"))}>{t("saUninstallConfirm")}</button><button type="button" className="button" onClick={() => setConfirm(null)}>{t("cancel")}</button></>
        : <button type="button" className="button" disabled={busy !== null} onClick={() => setConfirm("uninstall")}>{t("saUninstall")}</button>)}
      {second && (confirm === "remove"
        ? <><button type="button" className="button danger" disabled={busy !== null} onClick={() => void run("remove", () => data.providerAction!(provider.id, "remove-instance"), t("saAccountRemoved"))}>{t("saRemoveAccountConfirm")}</button><button type="button" className="button" onClick={() => setConfirm(null)}>{t("cancel")}</button></>
        : <button type="button" className="button danger" disabled={busy !== null} onClick={() => setConfirm("remove")}>{t("saRemoveAccount")}</button>)}
      {second && IN_APP_LOGIN_DRIVERS.includes(driver) && folder && <button type="button" className="button" disabled={busy !== null} onClick={() => onSignIn(provider, folder)}>{t("aiLogin")}</button>}
    </div>
    {message && <p className={message.ok ? "sa-note" : "sa-error"} role={message.ok ? "status" : "alert"}>{message.text}</p>}
    <form className="sa-editor" onSubmit={async event => {
      event.preventDefault();
      await run("save", async () => { setInstance(await admin.updateInstance(provider.id, draft)); setDraft({}); await data.providerAction?.(provider.id, "refresh", { models: true }).catch(() => null); }, t("saSaved"));
    }}>
      <label className="sa-field">{t("saDisplayName")}<input value={value("displayName") ?? ""} maxLength={64} onChange={event => set({ displayName: event.currentTarget.value })} /></label>
      <label className="sa-field">{t("saBinaryPath")}<input value={value("binaryPath") ?? ""} placeholder={driver === "claudeAgent" ? "claude" : driver} spellCheck={false} onChange={event => set({ binaryPath: event.currentTarget.value })} /></label>
      {SECOND_ACCOUNT_DRIVERS.includes(driver) && <label className="sa-field">{t(driver === "codex" ? "saShadowHome" : "saClaudeHome")}
        <input value={value(homeKey) ?? ""} placeholder={driver === "codex" ? "~/.codex-arca/work" : "~/.claude"} spellCheck={false} onChange={event => set({ [homeKey]: event.currentTarget.value })} /></label>}
      <label className="sa-field">{t("saLaunchArgs")}<input value={value("launchArgs") ?? ""} placeholder={ARGS_HINT} spellCheck={false} onChange={event => set({ launchArgs: event.currentTarget.value })} /></label>
      <label className="sa-field">{t("saCustomModels")}<textarea rows={2} value={(value("customModels") ?? []).join("\n")} onChange={event => set({ customModels: event.currentTarget.value.split("\n").map(m => m.trim()).filter(Boolean) })} /></label>
      <div className="sa-field">{t("saEnvironment")}
        {env.map((variable, index) => <div key={index} className="sa-env">
          <input className="sa-input" aria-label={t("saVarName")} value={variable.name} spellCheck={false} onChange={event => set({ environment: env.map((v, i) => i === index ? { ...v, name: event.currentTarget.value } : v) })} />
          <input className="sa-input" aria-label={t("saVarValue")} type={variable.sensitive ? "password" : "text"} value={variable.value} spellCheck={false} autoComplete="off"
            placeholder={variable.redacted ? t("saVarSaved") : ""} disabled={variable.redacted}
            onChange={event => set({ environment: env.map((v, i) => i === index ? { ...v, value: event.currentTarget.value } : v) })} />
          <label><input type="checkbox" checked={variable.sensitive} disabled={variable.redacted} onChange={event => set({ environment: env.map((v, i) => i === index ? { ...v, sensitive: event.currentTarget.checked } : v) })} />{t("saVarSecret")}</label>
          <button type="button" className="button danger" aria-label={t("saRemove")} onClick={() => set({ environment: env.filter((_, i) => i !== index) })}>{t("saRemove")}</button>
        </div>)}
        <div className="sa-actions"><button type="button" className="button" onClick={() => set({ environment: [...env, { name: "", value: "", sensitive: false }] })}>{t("saAddVariable")}</button></div>
      </div>
      <div className="sa-actions"><button type="submit" className="button primary" disabled={!dirty || busy !== null}>{t(busy === "save" ? "saSaving" : "saSave")}</button></div>
    </form>
  </div>;
}

/** A second account of a driver: its own sign-in folder, so two subscriptions can be used side by side. */
export function AddAccount({ data, driver, onAdded }: { data: DesktopData; driver: ChatProvider; onAdded: (added: ProviderInstance) => void }) {
  const { t } = useLanguage();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  return <form className="sa-actions" onSubmit={async event => {
    event.preventDefault(); setBusy(true); setError(undefined);
    try { const added = await data.admin!.addAccount(driver.driver ?? driver.id, name.trim()); setName(""); onAdded(added); }
    catch (e) { setError(reasonOf(e) ?? t("saActionFailed")); } finally { setBusy(false); }
  }}>
    <input className="sa-input" aria-label={t("saAccountName")} placeholder={t("saAccountName")} value={name} maxLength={64} onChange={event => setName(event.currentTarget.value)} />
    <button type="submit" className="button" disabled={busy || !name.trim()}>{t("saAddAccount")}</button>
    {error && <span className="sa-error" role="alert">{error}</span>}
  </form>;
}
