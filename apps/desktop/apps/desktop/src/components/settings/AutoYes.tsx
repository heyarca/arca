import { useEffect, useRef, useState } from "react";
import { autoActions, type AutoPolicy, type AutoScope, type AutoUpdate, type AutoYesApi } from "../../data/autoYes";
import { Select, SelectItem } from "../Select";
import { useLanguage } from "../../strings/language";
import { dateAndTime } from "../../strings/format";
import "../../styles/settings-admin.css";
import "../../styles/auto-yes.css";

const setups = {
  gmailImport: "mailSetup", gmailAnalysis: "aiSetup", scribe: "scribeSetup", audioSync: "deviceSetup", draftSync: "deviceSetup",
} as const;

function same(a: AutoScope, b: AutoScope) {
  return a.kind === b.kind && a.id === b.id && a.label === b.label && a.group === b.group && a.requires === b.requires
    && a.filter === b.filter && a.metered === b.metered;
}
function includes(list: AutoScope[], scope: AutoScope) {
  return list.some(s => same(s, scope));
}
function eligible(list: AutoScope[], scope: AutoScope) {
  return !scope.requires || list.some(s => s.kind === "gmailImport" && s.id === scope.requires);
}
function add(list: AutoScope[], scope: AutoScope) {
  const next = list.filter(s => !scope.group || scope.group !== s.group);
  return [...next, scope];
}

export function AutoYes({ api, account }: { api: AutoYesApi; account: string | null }) {
  const { t, lang } = useLanguage();
  const [policy, setPolicy] = useState<AutoPolicy>();
  const [options, setOptions] = useState<AutoScope[]>();
  const [mailId, setMailId] = useState<string>();
  const [draft, setDraft] = useState<AutoScope[]>();
  const [review, setReview] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [refresh, reload] = useState(0);
  const heading = useRef<HTMLHeadingElement>(null);
  const generation = useRef(0);
  useEffect(() => {
    const request = ++generation.current;
    const changed = () => reload(n => n + 1);
    window.addEventListener("arca:auto-yes-changed", changed);
    setMailId(undefined); setPolicy(undefined); setOptions(undefined); setDraft(undefined);
    setError(false); setReview(false); setBusy(false);
    const fail = () => { if (request === generation.current) setError(true); };
    // Local settings, including Pause, must remain accessible while destinations are offline.
    void api.read().then(p => { if (request === generation.current) setPolicy(p); }, fail);
    void api.choices().then(rows => { if (request === generation.current) setOptions(rows); }, fail);
    return () => {
      ++generation.current;
      window.removeEventListener("arca:auto-yes-changed", changed);
    };
  }, [api, account, refresh]);
  useEffect(() => { if (review) heading.current?.focus(); }, [review]);

  async function save(command: AutoUpdate) {
    const request = generation.current;
    setBusy(true); setError(false);
    try {
      const saved = await api.update(command);
      if (request !== generation.current) return;
      setPolicy(saved); setDraft(undefined); setReview(false);
    } catch {
      if (request === generation.current) setError(true);
    } finally {
      if (request === generation.current) setBusy(false);
    }
  }
  const available = options ?? [];
  const saved = policy?.selected ?? [];
  const chosen = draft ?? available.filter(o => includes(saved, o));
  const filters = available.filter(o => o.kind === "gmailImport");
  const filter = filters.find(o => o.id === mailId) ?? filters.find(o => includes(chosen, o)) ?? filters[0];
  function destination(s: AutoScope) {
    const billing = s.metered === undefined ? undefined : t(s.metered ? "gmailMemory.metered" : "gmailMemory.subscription");
    return [s.label, s.filter && t(`gmailMemory.${s.filter}`), billing].filter(Boolean).join(t("actionsUi.separator"));
  }
  function shown(o: AutoScope) {
    return o.kind === "gmailImport" ? o.id === filter?.id : !o.requires || o.requires === filter?.id;
  }
  const active = !!saved.length && !policy?.paused;
  const removed = saved.filter(o => !includes(chosen, o));
  const unchanged = !removed.length && saved.length === chosen.length;
  const resume = unchanged && policy?.paused;
  function choose(scope: AutoScope, on: boolean) {
    const next = on ? add(chosen, scope) : chosen.filter(o => !same(o, scope));
    setDraft(next.filter(s => eligible(next, s)));
  }
  function selectAll() {
    // Keep a chosen filter and never broaden it to another mailbox or folder.
    let next = [...chosen];
    for (const kind of autoActions) {
      for (const s of available.filter(o => o.kind === kind && shown(o))) {
        if (includes(next, s) || (s.group && next.some(p => p.group === s.group)) || !eligible(next, s)) continue;
        next = add(next, s);
      }
    }
    setDraft(next);
  }
  return <>
    <section className="sa-section auto-yes">
      <div className="sa-row">
        <span>{account || t("autoYes.local")}<small role="status">{!policy ? t("autoYes.pending") :
          policy.paused ? t("autoYes.paused") : active ? t("autoYes.on") : t("autoYes.off")}</small></span>
        {active && <button type="button" className="button" disabled={busy} onClick={() => void save({ op: "pause" })}>{t("autoYes.pause")}</button>}
      </div>
      {error && <p role="alert" className="sa-note">{t("autoYes.error")}</p>}
      {!review && <div className="sa-actions">
        <button type="button" className="button" disabled={busy} onClick={() => reload(n => n + 1)}>{t("autoYes.refresh")}</button>
        {!!saved.length && <button type="button" className="button danger" disabled={busy} onClick={() => void save({ op: "disable" })}>{t("autoYes.disable")}</button>}
      </div>}
      {!options && !error && <p className="sa-note">{t("autoYes.loading")}</p>}
      {policy && options && (review ? <>
        <h3 ref={heading} tabIndex={-1}>{t("autoYes.confirm")}</h3>
        <p className="sa-note">{t("autoYes.unchanged")}</p>
        {chosen.map(o => <div key={o.kind + o.id} className="sa-row auto-choice"><span>
          {t(`autoYes.${o.kind}`)}<small>{destination(o)}</small><small>{t(`autoYes.${o.kind}Hint`)}</small>
        </span></div>)}
        {removed.map(o => <p className="sa-note" key={o.kind + o.id}>{[t("autoYes.revoke"), t(`autoYes.${o.kind}`), destination(o)].join(t("actionsUi.separator"))}</p>)}
        <p className="sa-note">{t("autoYes.later")}</p>
        <div className="sa-actions">
          <button className="button" type="button" disabled={busy} onClick={() => setReview(false)}>{t("autoYes.back")}</button>
          <button className="button primary" type="button" disabled={busy || !chosen.length} onClick={() => void save({
            op: "enable", revision: policy.revision, profile: policy.profile, choices: chosen,
          })}>{t(active ? "autoYes.update" : "autoYes.enable").replace("{n}", String(chosen.length))}</button>
        </div>
      </> : <>
        <h3>{t("autoYes.intro")}</h3>
        <div className="sa-actions">
          <button type="button" className="button" disabled={busy || !options.length} onClick={selectAll}>{t("autoYes.selectAll")}</button>
          <button type="button" className="button" disabled={busy || !chosen.length} onClick={() => setDraft([])}>{t("autoYes.clear")}</button>
        </div>
        {filters.length > 1 && <div className="sa-row">
          <span>{t("gmailMemory.filter")}</span>
          <Select aria-label={t("gmailMemory.filter")} selectedKey={filter?.id} isDisabled={busy} onSelectionChange={key => {
            if (key === filter?.id) return;
            setMailId(String(key));
            setDraft(chosen.filter(o => o.kind !== "gmailImport" && o.kind !== "gmailAnalysis"));
          }}>
            {filters.map(o => <SelectItem key={o.id} id={o.id}>{o.filter ? t(`gmailMemory.${o.filter}`) : o.label}</SelectItem>)}
          </Select>
        </div>}
        {autoActions.map(kind => {
          const rows = available.filter(o => o.kind === kind && shown(o));
          const name = t(`autoYes.${kind}`);
          return rows.length ? rows.map(o => <label className="sa-row auto-choice" key={kind + o.id}>
            <span>{name}<small>{destination(o)}</small><small>{t(eligible(chosen, o) ? `autoYes.${kind}Hint` : "autoYes.noMail")}</small></span>
            <input type="checkbox" checked={includes(chosen, o)} disabled={busy || !eligible(chosen, o)}
              onChange={e => choose(o, e.currentTarget.checked)} />
          </label>) : <div key={kind} className="sa-row auto-choice"><span>{name}<small>{t(`autoYes.${setups[kind]}`)}</small></span></div>;
        })}
        {saved.some(s => !includes(available, s)) && <p role="status" className="sa-note">{t("autoYes.missing")}</p>}
        <div className="sa-actions">
          <button type="button" className="button primary" disabled={busy || !chosen.length || (active && unchanged)}
            onClick={() => setReview(true)}>{resume ? t("autoYes.resume") : t("autoYes.review").replace("{n}", String(chosen.length))}</button>
        </div>
      </>)}
      <p className="sa-note">{t("autoYes.boundary")}</p>
    </section>
    {!!policy?.history.length && <section className="sa-section auto-yes">
      <h3>{t("autoYes.history")}</h3>
      <ol>{policy.history.map(({ at, event, scope }, index) => <li key={index}>
        <span>{scope && <>{t(`autoYes.${scope.kind}`)}{t("actionsUi.separator")}</>}{t(`autoYes.${event}`)}</span>
        {scope && <small>{destination(scope)}</small>}
        <small>{dateAndTime(new Date(at).toISOString(), lang)}</small>
      </li>)}</ol>
    </section>}
  </>;
}

/** A recording can opt out even when recurring approval exists. */
export function RecordingExclusion({ api, id }: { api: AutoYesApi; id: string }) {
  const { t } = useLanguage();
  const [value, setValue] = useState<boolean>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  useEffect(() => {
    let mounted = true;
    void api.excluded(id).then(enabled => { if (mounted) setValue(enabled); }, () => { if (mounted) setError(true); });
    return () => { mounted = false; };
  }, [api, id]);
  return <div className="auto-exclusion">
    <label className="sa-row"><span>{t("autoYes.exclude")}<small>{t("autoYes.excludeHelp")}</small></span>
      <input type="checkbox" checked={value ?? false} disabled={busy || value === undefined} onChange={async e => {
        setBusy(true); setError(false);
        try { setValue(await api.exclude(id, e.currentTarget.checked)); } catch { setError(true); } finally { setBusy(false); }
      }} />
    </label>
    {error && <small role="alert">{t("autoYes.error")}</small>}
  </div>;
}
