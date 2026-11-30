import { checkProviderModels } from "../data/checkProviderModels";
import { useEffect, useRef, useState } from "react";
import type { ChatProvider, DesktopData, ProviderAction, SetupState } from "../data/contract";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import { markFor, ProviderLogo } from "./ModelPicker";
import "../styles/provider-setup.css";

const stateLabels = { ready: "aiReady", checking: "aiChecking", signIn: "aiSignInNeeded", disabled: "aiDisabled",
  install: "aiMissing", attention: "aiAttention" } as const;
const installGuides: Record<string, string> = {
  claudeAgent: "https://code.claude.com/docs/en/setup", codex: "https://developers.openai.com/codex/cli/",
  cursor: "https://cursor.com/docs/cli/installation", grok: "https://grok.com/build", kiro: "https://kiro.dev/docs/cli/",
  pi: "https://pi.dev/", opencode: "https://opencode.ai/docs/", fx: "https://fx.sh/",
};

export function ProviderSetup({ data, onDone }: { data: DesktopData; onDone?: () => void }) {
  const { t } = useLanguage();
  const [providers, setProviders] = useState<ChatProvider[]>([]);
  const [error, setError] = useState(false);
  const [revision, setRevision] = useState(0);
  const [busy, setBusy] = useState(false);
  const [active, setActive] = useState<{ id: string; kind: "auth-status" | "install-status" } | null>(null);
  const [flow, setFlow] = useState<SetupState>(null);
  const form = useRef<HTMLFormElement>(null);
  const firstButton = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (onDone) firstButton.current?.focus(); }, [onDone]);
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

  async function run(p: ChatProvider, action: ProviderAction | "terminal" | "guide", input = {}) {
    setBusy(true); setError(false);
    try {
      if (action === "terminal") await data.loginInTerminal?.(p.driver ?? p.id);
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
  const locked = busy || !!active;
  return <section className="ai-setup" aria-label={t("aiConnect")}>
    <header><ArcaPet size="card" colorId="arca" /><div><h2>{t("aiConnect")}</h2><p>{t("aiIntro")}</p></div></header>
    {!providers.length && !error && <p role="status">{t("aiChecking")}</p>}
    <ul>{providers.map(p => {
      const driver = p.driver ?? p.id;
      const state = p.state ?? (p.available ? "ready" : "attention");
      const action = state === "disabled" ? "enable" : state === "install" ? p.setup?.canInstall ? "install" : "guide"
        : p.setup?.canAuthenticate ? "sign-in" : "terminal";
      const hasAction = action === "guide" ? !!(p.setup?.documentationUrl || installGuides[driver])
        : action === "terminal" ? !!data.loginInTerminal && (Object.hasOwn(installGuides, driver) || driver === "muse") : !!data.providerAction;
      return <li key={p.id}><ProviderLogo mark={markFor(driver)} size={22} />
        <div><strong>{p.name}</strong><span title={p.message} data-ready={state === "ready"}>{t(stateLabels[state])}</span></div>
        {state !== "ready" && state !== "checking" && hasAction && <button type="button" disabled={locked}
          onClick={() => void run(p, action)}>{t(action === "enable" ? "aiEnable" : action === "install" || action === "guide" ? "aiInstall" : "aiLogin")}</button>}
        {p.state !== "disabled" && data.providerAction && <button type="button" disabled={locked} className="ai-refresh"
          aria-label={t("aiRefresh") + " " + p.name} title={t("aiRefresh")} onClick={() => void run(p, "refresh", { models: true })}>{t("aiRefreshSymbol")}</button>}
      </li>;
    })}</ul>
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
    {error && <p role="alert">{t("aiFailed")} <button onClick={() => { setError(false); setRevision(v => v + 1); }}>{t("aiRefresh")}</button></p>}
    {onDone && <footer><button ref={firstButton} type="button" onClick={onDone}>{t(providers.some(p => p.available) ? "aiContinue" : "aiSkip")}</button></footer>}
  </section>;
}
