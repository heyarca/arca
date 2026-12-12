import { useState } from "react";
import type { AdminData, SecretsState } from "../../data/admin";
import { reasonOf, useLoad } from "../../data/useLoad";
import { useLanguage } from "../../strings/language";
import { Select, SelectItem } from "../Select";
import "../../styles/settings-admin.css";

const ACCOUNT_HINT = "team.1password.com";
const REFERENCE_HINT = "op://vault/item/field";

/** 1Password as a secret provider: an agent or a provider setting may name `op://vault/item/field`; Arca reads it when needed and never stores the value. */
export function SecretsPage({ admin }: { admin: AdminData }) {
  const { t } = useLanguage();
  const state = useLoad<SecretsState>(() => admin.secrets());
  const [name, setName] = useState("");
  const [account, setAccount] = useState("");
  const [reference, setReference] = useState("");
  const [using, setUsing] = useState("");
  const [error, setError] = useState<string>();
  const [checked, setChecked] = useState<{ ok: boolean; detail: string | null }>();
  const providers = state.value?.providers ?? [];
  const provider = using || providers[0]?.id || "";
  return <>
    <section className="sa-section" aria-label={t("saSecretProviders")}>
      <h3>{t("saSecretProviders")}</h3>
      <p className="sa-note">{t("saSecretsNote")}</p>
      {state.value && !state.value.enabled && <p className="sa-note">{t("saSecretsOff")}</p>}
      {providers.length > 0 && <ul className="sa-list">{providers.map(p => <li key={p.id}>
        <div>{p.label}<small>{p.account ?? p.kind}</small></div>
        <button type="button" className="button danger" onClick={async () => {
          setError(undefined);
          try { state.setValue(await admin.removeSecretProvider(p.id)); } catch (e) { setError(reasonOf(e) ?? t("saSaveFailed")); }
        }}>{t("saRemove")}</button></li>)}</ul>}
      <form className="sa-editor" onSubmit={async event => {
        event.preventDefault(); setError(undefined);
        try { state.setValue(await admin.addSecretProvider(name, account)); setName(""); setAccount(""); } catch (e) { setError(reasonOf(e) ?? t("saSaveFailed")); }
      }}>
        <label className="sa-field">{t("saSecretName")}<input value={name} maxLength={64} onChange={event => setName(event.currentTarget.value)} /></label>
        <label className="sa-field">{t("saSecretAccount")}<input value={account} maxLength={128} placeholder={ACCOUNT_HINT} onChange={event => setAccount(event.currentTarget.value)} /></label>
        <div className="sa-actions"><button type="submit" className="button primary" disabled={!name.trim() || !account.trim()}>{t("saAddProvider")}</button></div>
      </form>
      {error && <p className="sa-error" role="alert">{error}</p>}
      {state.failed && !state.value && <p className="sa-error" role="alert">{t("loadError")}</p>}
    </section>
    {providers.length > 0 && <section className="sa-section" aria-label={t("saCheckSecret")}>
      <h3>{t("saCheckSecret")}</h3>
      <p className="sa-note">{t("saCheckNote")}</p>
      <form className="sa-editor" onSubmit={async event => {
        event.preventDefault(); setChecked(undefined);
        try { setChecked(await admin.checkSecret(provider, reference)); } catch { setChecked({ ok: false, detail: null }); }
      }}>
        {providers.length > 1 && <Select className="sa-field" label={t("saSecretProvider")} selectedKey={provider} onSelectionChange={key => setUsing(String(key))}>
          {providers.map(p => <SelectItem key={p.id} id={p.id} textValue={p.label}>{p.label}</SelectItem>)}</Select>}
        <label className="sa-field">{t("saSecretReference")}<input value={reference} maxLength={1024} placeholder={REFERENCE_HINT} onChange={event => setReference(event.currentTarget.value)} /></label>
        <div className="sa-actions"><button type="submit" className="button" disabled={!reference.trim()}>{t("saCheck")}</button></div>
      </form>
      {checked && <p className={checked.ok ? "sa-note" : "sa-error"} role="status">{checked.ok ? t("saSecretReadable") : checked.detail ?? t("saSecretUnreadable")}</p>}
    </section>}
  </>;
}
