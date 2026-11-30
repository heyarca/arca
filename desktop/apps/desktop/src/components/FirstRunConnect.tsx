import { useCallback, useEffect, useRef, useState } from "react";
import type { ChatProvider, DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { ProviderLogo } from "./ModelPicker";
import "../styles/first-run.css";

// A brand-new Mac with no AI connected: the chat itself asks for one subscription. ChatGPT (Codex)
// and Claude are the two buttons; every other provider stays in Settings. An account the Mac is
// already signed in to is ready before this ever shows.
const PRIMARY: { driver: string; mark: "openai" | "claude"; connect: StringKey; name: StringKey }[] = [
  { driver: "codex", mark: "openai", connect: "firstRunConnectChatGPT", name: "firstRunChatGPT" },
  { driver: "claudeAgent", mark: "claude", connect: "firstRunConnectClaude", name: "firstRunClaude" },
];
const installGuides: Record<string, string> = {
  codex: "https://developers.openai.com/codex/cli/", claudeAgent: "https://code.claude.com/docs/en/setup",
};

export type AiStatus = {
  /** null until the engine has answered and finished checking; true once any provider can chat. */
  ready: boolean | null;
  providers: ChatProvider[];
  /** Asks the engine to probe again (after a sign-in elsewhere), then re-reads. */
  recheck: (id?: string) => Promise<void>;
  /** A sign-in started outside Arca: once any provider is ready, Arca comes back to the front. */
  expectSignIn: () => void;
};

/** Whether this Mac has an AI that can chat. Polls only while it has none. */
export function useAiStatus(data: DesktopData): AiStatus {
  const [providers, setProviders] = useState<ChatProvider[] | null>(null);
  const [failed, setFailed] = useState(false);
  const list = data.listChatProviders;
  const read = useCallback(async () => {
    if (!list) return;
    try { setProviders(await list()); setFailed(false); } catch { setFailed(true); }
  }, [list]);
  const anyReady = providers?.some(p => p.available) ?? false;
  useEffect(() => {
    void read();
    const again = () => void read();
    window.addEventListener("focus", again);
    window.addEventListener("arca:providers-changed", again);
    const poll = anyReady ? undefined : setInterval(again, 2500);
    return () => { clearInterval(poll); window.removeEventListener("focus", again); window.removeEventListener("arca:providers-changed", again); };
  }, [read, anyReady]);
  const expecting = useRef(false);
  useEffect(() => {
    if (!anyReady || !expecting.current) return;
    expecting.current = false;
    window.dispatchEvent(new Event("arca:providers-changed"));
    void data.focusApp?.().catch(() => undefined);
  }, [anyReady, data]);
  const expectSignIn = useCallback(() => { expecting.current = true; }, []);
  const recheck = useCallback(async (id?: string) => {
    if (id) await data.providerAction?.(id, "refresh").catch(() => null);
    await read();
  }, [data, read]);
  // Without a provider list (a host that cannot tell), the chat behaves as before.
  const ready = !list ? true : anyReady ? true
    : providers === null || failed || !providers.length || providers.some(p => p.state === "checking") ? null : false;
  return { ready, providers: providers ?? [], recheck, expectSignIn };
}

type Step = { kind: "waiting"; id: string; name: StringKey } | { kind: "install"; name: StringKey } | { kind: "failed" } | null;

export function FirstRunConnect({ data, ai, queued }: { data: DesktopData; ai: AiStatus; queued: string | null }) {
  const { t } = useLanguage();
  const [step, setStep] = useState<Step>(null);
  const waitingFor = step?.kind === "waiting" ? step.id : null;
  const { recheck } = ai;
  // While a sign-in runs in Terminal and the browser, ask the engine to look again every few seconds.
  useEffect(() => {
    if (!waitingFor) return;
    const timer = setInterval(() => void recheck(waitingFor), 4000);
    return () => clearInterval(timer);
  }, [waitingFor, recheck]);
  if (ai.ready === true) return null;
  const rows = PRIMARY.flatMap(entry => {
    const provider = ai.providers.find(p => (p.driver ?? p.id) === entry.driver);
    return provider ? [{ ...entry, provider }] : [];
  });
  async function connect(provider: ChatProvider, driver: string, name: StringKey) {
    if (provider.state === "install") {
      setStep({ kind: "install", name });
      await data.openMarkdownLink(provider.setup?.documentationUrl ?? installGuides[driver]!).catch(() => undefined);
      return;
    }
    try {
      if (provider.state === "disabled") await data.providerAction?.(provider.id, "enable");
      if (data.loginInTerminal) await data.loginInTerminal(driver);
      else { window.dispatchEvent(new Event("arca:provider-settings")); return; }
      ai.expectSignIn();
      setStep({ kind: "waiting", id: provider.id, name });
    } catch { setStep({ kind: "failed" }); }
  }
  const checking = ai.ready === null;
  const status = step?.kind === "waiting" ? t("firstRunWaiting").replace("{name}", t(step.name))
    : step?.kind === "install" ? t("firstRunInstall").replace("{name}", t(step.name))
      : checking ? t("firstRunChecking") : null;
  return <section className="first-run" aria-label={t("firstRunTitle")}>
    {!checking && <><h2>{t("firstRunTitle")}</h2><p>{t("firstRunDetail")}</p></>}
    {!checking && rows.length > 0 && <div className="first-run-buttons">{rows.map(({ provider, driver, mark, connect: label, name }) =>
      <button key={provider.id} type="button" className="first-run-connect" aria-busy={waitingFor === provider.id || undefined}
        onClick={() => void connect(provider, driver, name)}><ProviderLogo mark={mark} size={18} /><span>{t(label)}</span></button>)}</div>}
    {status && <p className="first-run-status" role="status">{status}</p>}
    {step?.kind === "failed" && <p className="first-run-status" role="alert">{t("firstRunFailed")}</p>}
    {step?.kind === "waiting" && <button type="button" className="text-button" onClick={() => void ai.recheck(step.id)}>{t("aiRefresh")}</button>}
    {queued && <p className="first-run-queued"><span>{t("firstRunQueued")}</span> <q>{queued}</q></p>}
    {!checking && <button type="button" className="text-button first-run-other" onClick={() => window.dispatchEvent(new Event("arca:provider-settings"))}>{t("firstRunOther")}</button>}
  </section>;
}
