import { useCallback, useEffect, useRef, useState } from "react";
import { IN_APP_LOGIN_DRIVERS, type ChatProvider, type ChatSelection, type DesktopData } from "../data/contract";
import { friendlyProviderError, loginActive, useProviderLogin, type ProviderLogin } from "../data/providerLogin";
import { pollWhileVisible } from "../data/visiblePolling";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { BILLING_KEYS, ProviderLogo } from "./ModelPicker";
import { ProviderLoginPanel } from "./ProviderLoginPanel";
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
/** A sign-in started from here waits this long for the account to show up, then stops asking. */
export const SIGN_IN_WAIT_MS = 10 * 60 * 1000;
/** An in-app sign-in ends itself (Codex 15 min, Claude 10 min); this only stops waiting for the engine after that. */
const IN_APP_WAIT_MS = 20 * 60 * 1000;
const RECHECK_MS = 4000;
const LIST_MS = 2500;
/** How long the first engine probe may say "checking" before the buttons show anyway. */
const PATIENCE_MS = 8000;

const driverOf = (p: ChatProvider) => p.driver ?? p.id;
/** A provider a turn can run on: signed in, with at least one model. */
export const canChat = (p: ChatProvider) => p.available && p.models.length > 0;
/** Signed in to a subscription, not an API key. A host that does not say counts as one. */
export const canChatOnSubscription = (p: ChatProvider) => canChat(p) && p.subscription !== false;

/** What a first-run turn runs on: whatever this Mac already chats with, like T3 (Min 12/01: an
 * existing subscription, API key or gateway connects by itself; the user pays for their own AI).
 * The picked model wins, then a subscription, then any working provider. `only` binds it to one
 * provider instance (or driver, before the engine listed it). */
export function subscriptionSelection(providers: ChatProvider[], picked?: ChatSelection, only?: { provider?: string; driver?: string }): ChatSelection | undefined {
  const pool = providers.filter(p => canChat(p) && (!only || (only.provider ? p.id === only.provider : driverOf(p) === only.driver)));
  const chosen = pool.find(p => p.id === picked?.provider);
  const provider = (chosen && canChatOnSubscription(chosen) ? chosen : undefined) ?? pool.find(canChatOnSubscription) ?? chosen ?? pool[0];
  if (!provider) return undefined;
  const model = picked?.provider === provider.id ? provider.models.find(m => m.id === picked.model) : undefined;
  if (model) return { ...picked };
  const fallback = provider.models.find(m => m.isDefault) ?? provider.models[0]!;
  return { provider: provider.id, model: fallback.id, accessMode: provider.defaultMode };
}

export type SignInAttempt = { driver: string; provider?: string; name: StringKey; until: number };
const matches = (p: ChatProvider, a: { driver: string; provider?: string }) => a.provider ? p.id === a.provider : driverOf(p) === a.driver;

export type AiStatus = {
  /** null until the engine first answers; true once a subscription model can chat. */
  ready: boolean | null;
  providers: ChatProvider[];
  /** The last provider read failed. */
  failed: boolean;
  /** Asks the engine to probe one provider again (after a sign-in elsewhere), then re-reads. One at a time. */
  recheck: (id?: string) => Promise<void>;
  /** The one sign-in in flight outside Arca, if any. */
  attempt: SignInAttempt | null;
  /** The provider whose sign-in ran out of time, until another starts. */
  expired: StringKey | null;
  startSignIn: (attempt: Omit<SignInAttempt, "until"> & { until?: number }) => void;
  cancelSignIn: () => void;
  /** The sign-in that runs inside Arca (Codex, Claude): its code, waiting, and how it ended. */
  login: ProviderLogin;
};

/** Whether this Mac has an AI that can chat. Polls only while it has none, and only while visible. */
export function useAiStatus(data: DesktopData): AiStatus {
  const [providers, setProviders] = useState<ChatProvider[] | null>(null);
  const [failed, setFailed] = useState(false);
  const list = data.listChatProviders;
  const read = useCallback(async (background = false) => {
    if (!list) return;
    try { setProviders(await list(background ? { background } : undefined)); setFailed(false); } catch { setFailed(true); }
  }, [list]);
  const anyReady = providers?.some(canChat) ?? false;
  // A read that fails right after launch is the engine still starting, not "no AI": stay quiet and
  // keep retrying (below) until the engine has had PATIENCE_MS to answer.
  const [grace, setGrace] = useState(true);
  useEffect(() => { const timer = setTimeout(() => setGrace(false), PATIENCE_MS); return () => clearTimeout(timer); }, []);
  useEffect(() => {
    void read();
    const again = () => void read();
    window.addEventListener("focus", again);
    window.addEventListener("arca:providers-changed", again);
    const stop = anyReady ? undefined : pollWhileVisible(() => void read(true), LIST_MS, false);
    return () => { stop?.(); window.removeEventListener("focus", again); window.removeEventListener("arca:providers-changed", again); };
  }, [read, anyReady]);
  const probing = useRef(false);
  const recheck = useCallback(async (id?: string) => {
    if (probing.current) return;
    probing.current = true;
    try {
      if (id) await data.providerAction?.(id, "refresh").catch(() => null);
      await read();
    } finally { probing.current = false; }
  }, [data, read]);
  const [attempt, setAttempt] = useState<SignInAttempt | null>(null);
  const [expired, setExpired] = useState<StringKey | null>(null);
  const startSignIn = useCallback((next: Omit<SignInAttempt, "until"> & { until?: number }) => { setExpired(null); setAttempt({ ...next, until: next.until ?? Date.now() + SIGN_IN_WAIT_MS }); }, []);
  const cancelSignIn = useCallback(() => setAttempt(null), []);
  const probeId = attempt ? attempt.provider ?? providers?.find(p => matches(p, attempt))?.id : undefined;
  const probeRef = useRef(probeId);
  probeRef.current = probeId;
  const recheckRef = useRef(recheck);
  recheckRef.current = recheck;
  // The in-app sign-in ended: a success asks the engine to look at once (the poll below keeps going);
  // any other ending stops waiting, and the panel says why.
  const providersRef = useRef(providers);
  providersRef.current = providers;
  const login = useProviderLogin(data, finished => {
    if (finished.phase !== "succeeded") { setAttempt(null); return; }
    const row = providersRef.current?.find(p => driverOf(p) === finished.driver);
    void recheckRef.current(probeRef.current ?? row?.id);
  });
  // While a sign-in runs in Terminal and the browser, ask the engine to look again every few
  // seconds, while the window is visible, until it lands or the wait runs out.
  useEffect(() => {
    if (!attempt) return;
    const timer = setTimeout(() => { setAttempt(null); setExpired(attempt.name); }, Math.max(0, attempt.until - Date.now()));
    const stop = pollWhileVisible(() => void recheck(probeId), RECHECK_MS, false);
    return () => { clearTimeout(timer); stop(); };
  }, [attempt, probeId, recheck]);
  // Only the provider this sign-in was for brings Arca back to the front.
  const landed = attempt ? providers?.some(p => matches(p, attempt) && canChat(p)) ?? false : false;
  useEffect(() => {
    if (!landed) return;
    setAttempt(null);
    window.dispatchEvent(new Event("arca:providers-changed"));
    void data.focusApp?.().catch(() => undefined);
  }, [landed, data]);
  // Without a provider list (a host that cannot tell), the chat behaves as before.
  // A signed-in provider whose models are still loading is a relaunch, not "no AI": same grace.
  const signedIn = providers?.some(p => p.authStatus === "authenticated") ?? false;
  const ready = !list ? true : anyReady ? true : (providers === null && !failed) || (grace && (providers === null || signedIn)) ? null : false;
  return { ready, providers: providers ?? [], failed, recheck, attempt, expired, startSignIn, cancelSignIn, login };
}

type Step = { kind: "install"; name: StringKey } | { kind: "failed" } | null;

export function FirstRunConnect({ data, ai, onConnect }: {
  data: DesktopData; ai: AiStatus;
  /** A sign-in started for this provider (a waiting first message goes out on it); null when cancelled. */
  onConnect?: (target: { driver: string; provider?: string } | null) => void;
}) {
  const { t } = useLanguage();
  const [step, setStep] = useState<Step>(null);
  const [patient, setPatient] = useState(true);
  useEffect(() => { const timer = setTimeout(() => setPatient(false), PATIENCE_MS); return () => clearTimeout(timer); }, []);
  const login = ai.login;
  // A sign-in that ended without an account: nothing is waiting for it any more.
  const loginPhase = login.state?.phase;
  const onConnectRef = useRef(onConnect);
  onConnectRef.current = onConnect;
  useEffect(() => { if (loginPhase === "cancelled" || loginPhase === "timedOut" || loginPhase === "failed") onConnectRef.current?.(null); }, [loginPhase]);
  if (ai.ready === true) return null;
  const rows = PRIMARY.map(entry => ({ ...entry, provider: ai.providers.find(p => driverOf(p) === entry.driver) }));
  // Buttons work without the engine's word (the CLI sign-in needs only the driver); a short
  // first probe shows one calm line instead, and a probe that hangs never hides them.
  const allChecking = ai.ready === null || (ai.providers.length > 0 && ai.providers.every(p => p.state === "checking"));
  const checking = patient && allChecking;
  const inApp = login.available;
  async function connect(row: typeof rows[number]) {
    const { provider, driver, name } = row;
    if (provider?.state === "install" && !inApp) {
      setStep({ kind: "install", name });
      await data.openMarkdownLink(provider.setup?.documentationUrl ?? installGuides[driver]!).catch(() => undefined);
      return;
    }
    try {
      if (provider?.state === "disabled") await data.providerAction?.(provider.id, "enable");
      setStep(null);
      if (inApp && IN_APP_LOGIN_DRIVERS.includes(driver)) {
        ai.startSignIn({ driver, provider: provider?.id, name, until: Date.now() + IN_APP_WAIT_MS });
        onConnect?.({ driver, provider: provider?.id });
        await login.start(driver);
        return;
      }
      if (!data.loginInTerminal) { window.dispatchEvent(new Event("arca:provider-settings")); return; }
      await data.loginInTerminal(driver);
      ai.startSignIn({ driver, provider: provider?.id, name });
      onConnect?.({ driver, provider: provider?.id });
    } catch { setStep({ kind: "failed" }); }
  }
  const attempt = ai.attempt;
  const loginRow = rows.find(r => r.driver === (login.state?.driver || attempt?.driver));
  const showPanel = inApp && !!login.state && !!loginRow;
  const status = showPanel ? null : attempt ? t("firstRunWaiting").replace("{name}", t(attempt.name))
    : step?.kind === "install" ? t("firstRunInstall").replace("{name}", t(step.name))
      : ai.expired ? t("firstRunExpired").replace("{name}", t(ai.expired))
        : checking ? t("firstRunChecking") : null;
  const busy = loginActive(login.state);
  return <section className="first-run" aria-label={t("firstRunTitle")}>
    {!checking && <><h2>{t("firstRunTitle")}</h2><p>{t("firstRunDetail")}</p></>}
    {!checking && !showPanel && <div className="first-run-buttons">{rows.map(row => {
      const err = row.provider && (row.provider.state === "attention" || row.provider.state === "signIn") ? friendlyProviderError(row.provider.message) : null;
      const checkingRow = row.provider?.state === "checking";
      const relogin = err?.kind === "expired";
      const label = relogin ? t("loginRelogin").replace("{name}", t(row.name)) : t(row.connect);
      const noteId = `first-run-${row.driver}`;
      return <div key={row.driver} className="first-run-option">
        <button type="button" className="first-run-connect" aria-busy={attempt?.driver === row.driver || undefined}
          aria-describedby={err || checkingRow ? noteId : undefined}
          onClick={() => void connect(row)}><ProviderLogo mark={row.mark} size={18} /><span>{label}</span></button>
        {checkingRow ? <span id={noteId} className="first-run-hint">{t("firstRunRowChecking")}</span>
          : err ? <span id={noteId} className="first-run-error" data-kind={err.kind} role="status">{t(err.key).replace("{name}", t(row.name))}
            {err.kind !== "expired" && <details className="login-details"><summary>{t("loginDetails")}</summary><pre>{err.raw.slice(0, 400)}</pre></details>}
          </span> : null}
      </div>;
    })}</div>}
    {showPanel && <ProviderLoginPanel login={login} name={t(loginRow!.name)}
      onRetry={() => void connect(loginRow!)} onOpenLink={url => data.openMarkdownLink(url).catch(() => undefined)}
      onInstall={() => { void data.openMarkdownLink(loginRow!.provider?.setup?.documentationUrl ?? installGuides[loginRow!.driver]!).catch(() => undefined); }} />}
    {status && <p className="first-run-status" role="status">{status}</p>}
    {step?.kind === "failed" && <p className="first-run-status" role="alert">{t("firstRunFailed")}</p>}
    {ai.failed && !checking && <p className="first-run-status" role="alert">{t("firstRunListError")}{" "}
      <button type="button" className="text-button" onClick={() => void ai.recheck()}>{t("tryAgain")}</button></p>}
    {attempt && !inApp && <div className="first-run-actions">
      <button type="button" className="text-button" onClick={() => void ai.recheck(attempt.provider ?? ai.providers.find(p => matches(p, attempt))?.id)}>{t("aiRefresh")}</button>
      <button type="button" className="text-button" onClick={() => { ai.cancelSignIn(); onConnect?.(null); }}>{t("firstRunCancel")}</button>
    </div>}
    {!checking && !busy && <button type="button" className="text-button first-run-other" onClick={() => window.dispatchEvent(new Event("arca:provider-settings"))}>{t("firstRunOther")}</button>}
  </section>;
}

/** A first message typed before any AI can take it, kept for this owner until the server accepts it. */
export type QueuedMessage = {
  /** Also the message id sent to the server, so a retry cannot post it twice. */
  id: string;
  text: string;
  /** Where it was typed: a new chat in this project folder or worktree, or this thread once created. */
  projectId: string | null;
  workspace: "folder" | "worktree";
  /** The local branch a new worktree starts from; unset: the project's current branch. */
  baseRef?: string;
  threadId: string | null;
  /** The provider the user clicked Connect for; it goes out only on that one. */
  driver?: string;
  provider?: string;
};

type QueueTarget = Pick<QueuedMessage, "threadId" | "projectId" | "workspace"> & { baseRef?: string | null };

function queueKey(owner: string, target: QueueTarget) {
  const legacy = `arcaQueuedMessage:${owner}`;
  if (!target.threadId && !target.projectId && target.workspace === "folder") return legacy;
  return legacy + ":" + JSON.stringify(target.threadId
    ? ["thread", target.threadId]
    : ["draft", target.projectId, target.workspace, target.baseRef ?? null]);
}

function readQueued(key: string): QueuedMessage | null {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(key) ?? "null");
    if (!value || typeof value !== "object") return null;
    const q = value as Partial<QueuedMessage>;
    if (typeof q.id !== "string" || typeof q.text !== "string" || !q.text.trim()) return null;
    return {
      id: q.id, text: q.text, projectId: typeof q.projectId === "string" ? q.projectId : null,
      workspace: q.workspace === "worktree" ? "worktree" : "folder", ...(q.workspace === "worktree" && typeof q.baseRef === "string" ? { baseRef: q.baseRef } : {}), threadId: typeof q.threadId === "string" ? q.threadId : null,
      ...(typeof q.driver === "string" ? { driver: q.driver } : {}), ...(typeof q.provider === "string" ? { provider: q.provider } : {}),
    };
  } catch { return null; }
}

export function useQueuedMessage(owner: string, target: QueueTarget) {
  const [, render] = useState(0);
  const memory = useRef<Record<string, QueuedMessage | null>>({});
  const key = queueKey(owner, target);
  const legacy = `arcaQueuedMessage:${owner}`;
  const read = useCallback((scope: string) => {
    if (scope in memory.current) return memory.current[scope] ?? null;
    const item = readQueued(scope);
    if (item && queueKey(owner, item) === scope) return item;
    const previous = readQueued(legacy);
    return previous && queueKey(owner, previous) === scope ? previous : null;
  }, [owner, legacy]);
  const write = useCallback((scope: string, value: QueuedMessage | null) => {
    memory.current = { ...memory.current, [scope]: value };
    try {
      const previous = readQueued(legacy);
      const previousScope = previous && queueKey(owner, previous);
      if (previous && previousScope && previousScope !== legacy) {
        if (previousScope !== scope && !readQueued(previousScope)) localStorage.setItem(previousScope, JSON.stringify(previous));
        localStorage.removeItem(legacy);
      }
      if (value) localStorage.setItem(scope, JSON.stringify(value)); else localStorage.removeItem(scope);
    } catch { /* kept for this session only */ }
    render(revision => revision + 1);
  }, [owner, legacy]);
  const update = useCallback((next: QueuedMessage | null | ((current: QueuedMessage | null) => QueuedMessage | null), threadId?: string) => {
    const scope = threadId ? queueKey(owner, { projectId: null, workspace: "folder", threadId }) : key;
    write(scope, typeof next === "function" ? next(read(scope)) : next);
  }, [owner, key, read, write]);
  return [read(key), update] as const;
}

/** The waiting message above the composer: send, edit, cancel, or confirm a replacement. */
export function QueuedCard({ queued, failed, canSend, replacement, via, onSend, onEdit, onCancel, onReplace, onKeep }: {
  queued: QueuedMessage; failed: boolean; canSend: boolean; replacement: string | null;
  /** The AI it goes out on and how that is paid for, once one is connected. */
  via?: { name: string; billing: ReturnType<typeof import("./ModelPicker").billingOf>; connected: boolean } | null;
  onSend: () => void; onEdit: () => void; onCancel: () => void; onReplace: () => void; onKeep: () => void;
}) {
  const { t } = useLanguage();
  return <div className="first-run-queued" role="group" aria-label={t("queuedTitle")}>
    <div className="first-run-queued-text">
      <p><span>{t(replacement ? "queuedReplaceAsk" : failed ? "queuedFailed" : canSend || via?.connected ? "queuedReady" : "firstRunQueued")}</span> <q>{queued.text}</q></p>
      {via && <p className="first-run-via" data-billing={via.billing ?? undefined}>{via.billing
        ? t("queuedVia").replace("{name}", via.name).replace("{billing}", t(BILLING_KEYS[via.billing])) : t("queuedViaName").replace("{name}", via.name)}</p>}
    </div>
    <div className="first-run-actions">{replacement ? <>
      <button type="button" className="text-button" onClick={onReplace}>{t("queuedReplace")}</button>
      <button type="button" className="text-button" onClick={onKeep}>{t("queuedKeep")}</button>
    </> : <>
      {canSend && <button type="button" className="text-button" onClick={onSend}>{t(failed ? "tryAgain" : "queuedSendNow")}</button>}
      <button type="button" className="text-button" onClick={onEdit}>{t("queuedEdit")}</button>
      <button type="button" className="text-button" onClick={onCancel}>{t("queuedCancel")}</button>
    </>}</div>
  </div>;
}
