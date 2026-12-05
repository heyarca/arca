import { useRef, useState } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import "../styles/chat-runs.css";

type Step = { phase: "idle" } | { phase: "starting" } | { phase: "ready" | "finishing"; url: string } | { phase: "failed"; url: string | null } | { phase: "done" };

/// An agent's MCP server that needs a sign-in. The agent keeps the credential: the user approves in
/// the browser, then pastes back the address the browser lands on (often a localhost page).
export function McpSignIn({ data, thread, server }: { data: DesktopData; thread: string; server: string }) {
  const { t } = useLanguage();
  const [step, setStep] = useState<Step>({ phase: "idle" });
  const [address, setAddress] = useState("");
  const attempt = useRef(0);
  const call = data.mcpSignIn!;
  const url = "url" in step ? step.url : null;
  const begin = async () => {
    const mine = ++attempt.current;
    setStep({ phase: "starting" });
    setAddress("");
    try {
      const result = await call(thread, "start", server);
      if (mine !== attempt.current) return;
      setStep(result.authorizationUrl ? { phase: "ready", url: result.authorizationUrl } : { phase: "done" });
    } catch { if (mine === attempt.current) setStep({ phase: "failed", url: null }); }
  };
  const finish = async (page: string) => {
    const mine = attempt.current;
    setStep({ phase: "finishing", url: page });
    try {
      await call(thread, "complete", server, address.trim());
      if (mine === attempt.current) setStep({ phase: "done" });
    } catch { if (mine === attempt.current) setStep({ phase: "failed", url: page }); }
  };
  if (step.phase === "done") return <p className="run-banner-note" role="status">{t("mcpSignedIn").replace("{server}", server)}</p>;
  return <section className="chat-approval" role="group" aria-label={t("mcpSignInTitle").replace("{server}", server)}>
    <small>{t("mcpSignInNeeded")}</small>
    <h3>{t("mcpSignInTitle").replace("{server}", server)}</h3>
    {step.phase === "idle" && <div className="chat-approval-actions"><button type="button" data-tone="primary" onClick={() => void begin()}>{t("mcpSignInStart")}</button></div>}
    {step.phase === "starting" && <p className="chat-approval-note" role="status">{t("mcpSignInStarting")}</p>}
    {url !== null && <form className="chat-approval" onSubmit={(event) => { event.preventDefault(); if (address.trim()) void finish(url); }}>
      <p className="chat-approval-note">{t("mcpSignInSteps")}</p>
      <div className="chat-approval-actions">
        <button type="button" onClick={() => { void data.openMarkdownLink(url).catch(() => undefined); }}>{t("mcpSignInOpen")}</button>
        <button type="button" onClick={() => { void data.copyMarkdownCode(url).catch(() => undefined); }}>{t("mcpSignInCopy")}</button>
      </div>
      <label className="question-custom"><span>{t("mcpSignInAddress")}</span>
        <input type="text" inputMode="url" autoComplete="off" spellCheck={false} maxLength={16384} value={address} disabled={step.phase === "finishing"}
          onChange={(event) => setAddress(event.target.value)} /></label>
      <div className="chat-approval-actions"><button type="submit" data-tone="primary" disabled={!address.trim() || step.phase === "finishing"}>{t("mcpSignInFinish")}</button></div>
    </form>}
    {step.phase === "failed" && <>
      <p role="alert" className="chat-approval-note">{t("mcpSignInFailed")}</p>
      {step.url === null && <div className="chat-approval-actions"><button type="button" onClick={() => void begin()}>{t("tryAgain")}</button></div>}
    </>}
  </section>;
}
