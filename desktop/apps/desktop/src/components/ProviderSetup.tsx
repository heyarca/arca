import { checkProviderModels } from "../data/checkProviderModels";
import { Fragment, useEffect, useRef, useState } from "react";
import { IN_APP_LOGIN_DRIVERS, type ChatProvider, type DesktopData, type ProviderAction, type SetupState } from "../data/contract";
import { friendlyProviderError, useProviderLogin } from "../data/providerLogin";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import { ProviderLoginPanel } from "./ProviderLoginPanel";
import { AddAccount, ProviderManage } from "./settings/ProviderManage";
import { Icon } from "./Icon";
import { ACCESS_CHANGED, ACCESS_MODE_KEYS, ACCESS_PREFERENCE_KEY, markFor, ProviderLogo, readAccessPreference } from "./ModelPicker";
import "../styles/provider-setup.css";
import "../styles/login-panel.css";

const stateLabels = { ready: "aiReady", checking: "aiChecking", signIn: "aiSignInNeeded", disabled: "aiDisabled",
  install: "aiMissing", attention: "aiAttention" } as const;
const installGuides: Record<string, string> = {
  claudeAgent: "https://code.claude.com/docs/en/setup", codex: "https://developers.openai.com/codex/cli/",
  cursor: "https://cursor.com/docs/cli/installation", grok: "https://grok.com/build", kiro: "https://kiro.dev/docs/cli/",
  pi: "https://pi.dev/", opencode: "https://opencode.ai/docs/", fx: "https://fx.sh/",
};

const ACCESS_MODES = ["full-access", "auto", "auto-accept-edits", "approval-required"] as const;
// Advanced: Full access is the default and the model picker no longer shows the modes.
function AccessModeSetting() {
  const { t } = useLanguage();
  const [mode, setMode] = useState(() => readAccessPreference() ?? "full-access");
  return <details className="ai-advanced"><summary>{t("aiAdvanced")}</summary>
    <p>{t("aiAccessIntro")}</p>
    <div className="model-segment" role="radiogroup" aria-label={t("modelAccess")}>
      {ACCESS_MODES.map(id => <button key={id} type="button" role="radio" aria-checked={mode === id} onClick={() => {
        setMode(id);
        try { if (id === "full-access") localStorage.removeItem(ACCESS_PREFERENCE_KEY); else localStorage.setItem(ACCESS_PREFERENCE_KEY, id); } catch { /* per-viewer preference only */ }
        window.dispatchEvent(new Event(ACCESS_CHANGED));
      }}>{t(ACCESS_MODE_KEYS[id]!)}</button>)}
    </div>
  </details>;
}

export function ProviderSetup({ data }: { data: DesktopData }) {
  const { t } = useLanguage();
  const [providers, setProviders] = useState<ChatProvider[]>([]);
  const [error, setError] = useState(false);
  const [importCount, setImportCount] = useState<number>();
  const [attention, setAttention] = useState<{ name: string; reason: string }[]>([]);
  const [revision, setRevision] = useState(0);
  const [busy, setBusy] = useState(false);
  const [active, setActive] = useState<{ id: string; kind: "auth-status" | "install-status" } | null>(null);
  const [flow, setFlow] = useState<SetupState>(null);
  const [managing, setManaging] = useState<string | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const login = useProviderLogin(data, finished => {
    if (finished.phase === "succeeded") {
      // Every instance of the driver: a second account signs in through the same flow.
      const rows = providersRef.current.filter(p => (p.driver ?? p.id) === finished.driver);
      if (rows.length) void Promise.all(rows.map(row => data.providerAction?.(row.id, "refresh", { models: true }).catch(() => null))).finally(() => { setRevision(v => v + 1); window.dispatchEvent(new Event("arca:providers-changed")); });

    }
  });
  const providersRef = useRef<ChatProvider[]>([]);
  providersRef.current = providers;
  useEffect(() => {
    let current = true;
    async function read() {
      try {
        const next = await data.listChatProviders?.();
        if (!current || !next) return;
        setProviders(next);
        checkProviderModels(data, next);
      } catch { if (current) setError(true); }
    }
    void read();
    const poll = setInterval(read, 4000);
    window.addEventListener("focus", read);
    return () => { current = false; clearInterval(poll); window.removeEventListener("focus", read); };
  }, [data, revision]);
  useEffect(() => {
    if (!active || !data.providerAction) return;
    let current = true;
    let timer: ReturnType<typeof setTimeout>;
    const action = data.providerAction;
    const check = async () => {
      try {
        const state = await action(active.id, active.kind);
        if (!current) return;
        setFlow(state);
        if (["failed", "cancelled", "succeeded"].includes(state?.phase ?? "")) {
          setActive(null); setRevision(v => v + 1); window.dispatchEvent(new Event("arca:providers-changed"));
        } else timer = setTimeout(check, 900);
      } catch { if (current) { setActive(null); setError(true); } }
    };
    void check();
    return () => { current = false; clearTimeout(timer); };
  }, [active, data]);

  async function run(p: ChatProvider, action: ProviderAction | "terminal" | "guide" | "login", input: Record<string, unknown> = {}) {
    setBusy(true); setError(false);
    try {
      if (action === "login") await login.start(p.driver ?? p.id, typeof input.home === "string" ? input.home : undefined);
      else if (action === "terminal") await data.loginInTerminal?.(p.driver ?? p.id);
      else if (action === "guide") await data.openMarkdownLink(p.setup?.documentationUrl ?? installGuides[p.driver ?? p.id]!);
      else {
        const next = await data.providerAction?.(p.id, action, input);
        if (action === "sign-in" || action === "install") {
          setFlow(next ?? null);
          setActive({ id: p.id, kind: action === "install" ? "install-status" : "auth-status" });
        }
      }
      setRevision(v => v + 1); window.dispatchEvent(new Event("arca:providers-changed"));
    } catch { setError(true); } finally { setBusy(false); }
  }
  const target = providers.find(p => p.id === active?.id);
  const interaction = flow?.interaction;
  const link = interaction?.url ?? flow?.authorizationUrl;
  const locked = busy || !!active || (login.state?.phase === "starting" || login.state?.phase === "waiting" || login.state?.phase === "verifying");
  // Signed-in providers first; everything else (including the ones that just say "off") folds away,
  // except a provider that needs attention or a sign-in, which stays in view with its button.
  const stateOf = (p: ChatProvider) => p.state ?? (p.available ? "ready" : "attention");
  // The two subscriptions (ChatGPT, Claude) always stay up top so signing in is one click away.
  const connected = providers.filter(p => stateOf(p) === "ready" || (stateOf(p) !== "disabled" && stateOf(p) !== "install" && stateOf(p) !== "checking" && (p.authStatus === "authenticated" || friendlyProviderError(p.message)?.kind === "expired"))
    || (IN_APP_LOGIN_DRIVERS.includes(p.driver ?? p.id) && stateOf(p) !== "disabled"));
  const others = providers.filter(p => !connected.includes(p));
  const loginRow = login.state ? providers.find(p => p.id === login.state?.driver) : undefined;
  const row = (p: ChatProvider) => {
      const driver = p.driver ?? p.id;
      const state = stateOf(p);
      const inApp = login.available && p.id === driver && IN_APP_LOGIN_DRIVERS.includes(driver);
      const err = state === "ready" || state === "disabled" ? null : friendlyProviderError(p.message);
      const action = state === "disabled" ? "enable" : state === "install" ? p.setup?.canInstall ? "install" : "guide"
        : inApp ? "login" : p.setup?.canAuthenticate ? "sign-in" : "terminal";
      const hasAction = action === "guide" ? !!(p.setup?.documentationUrl || installGuides[driver])
        : action === "terminal" ? p.id === driver && !!data.loginInTerminal && (Object.hasOwn(installGuides, driver) || driver === "muse") : action === "login" ? true : !!data.providerAction;
      const label = action === "enable" ? "aiEnable" : action === "install" || action === "guide" ? "aiInstall" : err?.kind === "expired" ? "aiRelogin" : "aiLogin";
      return <Fragment key={p.id}><li><ProviderLogo mark={markFor(driver)} size={22} />
        <div><strong>{p.name}</strong><span title={err ? undefined : p.message} data-ready={state === "ready"}>{err?.kind === "expired" ? t("aiExpired") : t(stateLabels[state])}</span>
          {state === "ready" && p.customClaudeServer && <small>{t("aiClaudeCustomServer")}</small>}
          {err && <small className="ai-error" data-kind={err.kind}>{t(err.key).replace("{name}", p.name)}
            {err.kind !== "expired" && <details><summary>{t("loginDetails")}</summary><pre>{err.raw.slice(0, 400)}</pre></details>}</small>}</div>
        {state !== "ready" && state !== "checking" && hasAction && <button type="button" disabled={locked}
          onClick={() => void run(p, action)}>{t(label)}</button>}
        {p.state !== "disabled" && data.providerAction && <button type="button" disabled={locked} className="ai-refresh"
          aria-label={t("aiRefresh") + " " + p.name} title={t("aiRefresh")} onClick={() => void run(p, "refresh", { models: true })}><Icon name="sync" /></button>}
        {data.admin && data.providerAction && <button type="button" disabled={busy} aria-expanded={managing === p.id}
          aria-label={t("saManage") + " " + p.name} onClick={() => setManaging(current => current === p.id ? null : p.id)}>{t("saManage")}</button>}
      </li>
      {managing === p.id && data.admin && <li className="ai-manage">
        <ProviderManage data={data} provider={p} onChanged={() => { setRevision(v => v + 1); window.dispatchEvent(new Event("arca:providers-changed")); }}
          onSignIn={(target, home) => void run(target, "login", { home })} />
        {p.id === driver && ["codex", "claudeAgent"].includes(driver) && login.available && <AddAccount data={data} driver={p}
          onAdded={added => { setRevision(v => v + 1); window.dispatchEvent(new Event("arca:providers-changed")); const folder = driver === "codex" ? added.shadowHomePath : added.homePath; if (folder) void login.start(driver, folder); }} />}
      </li>}
      </Fragment>;
  };
  return <section className="ai-setup" aria-label={t("aiConnect")}>
    <header><ArcaPet size="card" colorId="arca" /><div><h2>{t("aiConnect")}</h2><p>{t("aiIntro")}</p></div></header>
    {data.importT3Providers && <button type="button" disabled={locked} onClick={async () => {
      setBusy(true); setError(false); setImportCount(undefined); setAttention([]);
      try {
        const result = await data.importT3Providers!();
        setImportCount(result.imported.length);
        setAttention(result.attention ?? []);
        setRevision(value => value + 1);
        window.dispatchEvent(new Event("arca:providers-changed"));
      } catch { setError(true); } finally { setBusy(false); }
    }}>{t("aiImportT3")}</button>}
    {importCount !== undefined && <p role="status">{t("aiImportedT3").replace("{count}", String(importCount))}</p>}
    {attention.map(row => <p key={row.name} role="status">{t(row.reason === "signIn" ? "aiT3SignIn" : "aiT3Credential").replace("{name}", row.name)}</p>)}
    {!providers.length && !error && <p role="status">{t("aiChecking")}</p>}
    {loginRow && <ProviderLoginPanel login={login} name={loginRow.name} onRetry={() => void run(loginRow, "login")}
      onOpenLink={url => data.openMarkdownLink(url).catch(() => undefined)}
      onInstall={() => void run(loginRow, "guide")} />}
    <ul>{connected.map(row)}</ul>
    {others.length > 0 && <details className="ai-more"><summary>{t("aiAddOther")}</summary><ul>{others.map(row)}</ul></details>}
    {target && <div className="ai-flow">
      <strong>{target.name}</strong> <span role="status">{flow?.message || flow?.phase}</span>
      {link && <button type="button" onClick={async () => {
        try {
          await data.openMarkdownLink(link);
          if (interaction?.requiresConsent) await run(target, "respond", { flowId: flow?.flowId, interactionId: interaction.id, response: { type: "browser", action: "accept" } });
        } catch { setError(true); }
      }}>{t("aiOpenLogin")}</button>}
      {interaction?.userCode && <code>{interaction.userCode}</code>}
      {interaction?.output && <pre>{interaction.output}</pre>}
      {(interaction?.fields || interaction?.acceptsCallback || interaction?.type === "terminal") && <form key={interaction.id} ref={form} onSubmit={event => {
        event.preventDefault();
        const values = Object.fromEntries(new FormData(event.currentTarget));
        if (interaction.acceptsCallback) void run(target, "complete", { flowId: flow?.flowId, callbackUrl: values.callback });
        else void run(target, "respond", { flowId: flow?.flowId, interactionId: interaction.id,
          response: interaction.type === "terminal" ? { type: "terminal", data: String(values.terminal) + "\r" } : { type: "credentials", values } });
        form.current?.reset();
      }}>
        {(interaction.fields ?? [{ name: interaction.acceptsCallback ? "callback" : "terminal", label: t("aiResponse"), secret: false }]).map(f =>
          <label key={f.name}>{f.label}<input name={f.name} required type={f.secret ? "password" : "text"} autoComplete="off" /></label>)}
        <button disabled={busy}>{t("aiContinue")}</button>
      </form>}
      {active?.kind === "auth-status" && flow?.flowId && <button type="button" onClick={() => void run(target, "cancel", { flowId: flow.flowId })}>{t("cancel")}</button>}
    </div>}
    {!active && flow?.message && <p role="status">{flow.message}</p>}
    <AccessModeSetting />
    {error && <p role="alert">{t("aiFailed")} <button onClick={() => { setError(false); setRevision(v => v + 1); }}>{t("aiRefresh")}</button></p>}
  </section>;
}
