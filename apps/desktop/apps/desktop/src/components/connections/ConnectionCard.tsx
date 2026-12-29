import { useState, type ReactNode } from "react";
import { Icon } from "../Icon";
import { APP_MARKS } from "../../assets/appMarks";
import type { AppId, ConnectionsData, Reason } from "../../data/connections";
import { useLanguage } from "../../strings/language";
import { fill, words } from "./words";
import { useConnection } from "./useConnection";
import "../../styles/connections.css";

function AppMark({ app, size = 22 }: { app: AppId; size?: number }) {
  if (app === "MACCALENDAR") return <span className="connection-mark"><Icon name="calendar" /></span>;
  const { color, path } = APP_MARKS[app];
  return <svg className="connection-mark" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" focusable="false" style={color ? { color } : undefined}>
    <path d={path} fill="currentColor" />
  </svg>;
}

/**
 * One app, one card, everywhere it is offered: the chat, Settings → Connections, Memory. It says what
 * Arca reads before the sign-in, opens the app's own page, comes back by itself, and shows
 * "connected" only after the daemon read through the link once.
 */
export function ConnectionCard({ api, app, openLink, focusApp, variant = "row", onConnected, onReady, footer }: {
  api: ConnectionsData;
  app: AppId;
  openLink: (url: string) => Promise<void>;
  focusApp?: () => Promise<void>;
  variant?: "row" | "chat";
  /** Fires once, when this card went from waiting to connected in this window. */
  onConnected?: () => void;
  onReady?: () => void;
  /** Extra controls once connected (the chat's "go on" button). */
  footer?: (state: { connected: boolean; justConnected: boolean }) => ReactNode;
}) {
  const { lang } = useLanguage();
  const text = words[lang];
  const name = text.app[app];
  const { card, busy, connect, cancel, recheck, removed } = useConnection(api, app, { openLink, focusApp, onConnected, onReady });
  const [asking, setAsking] = useState(false);
  /** `stayed`: this Mac stopped, but the link still stands at the provider. */
  const [removing, setRemoving] = useState<null | "busy" | "failed" | "stayed">(null);
  const reason = (why: Reason) => fill(text.reason[why], { app: name });
  const disconnect = async () => {
    setRemoving("busy");
    try {
      const result = await api.disconnect(app);
      if (result.disconnected) { setRemoving(result.atProvider === false ? "stayed" : null); setAsking(false); removed(); return; }
      setRemoving("failed");
    } catch { setRemoving("failed"); }
  };
  const connected = card.phase === "connected";
  const macOff = app === "MACCALENDAR" && (card.mac === "denied" || card.mac === "restricted");
  const signInLabel = app === "MACCALENDAR" ? text.useMac : card.phase === "attention" ? text.signInAgain : fill(text.connect, { app: name });
  // A Mac with no Arca sign-in cannot start a connection: say that, instead of offering a button that cannot work.
  const why = card.reason ?? (card.phase === "notConnected" && !card.canConnect ? "signedOut" : undefined);
  const status = card.phase === "checking" ? text.checking
    : card.phase === "waiting" ? app === "MACCALENDAR" ? text.checking : text.waiting
    : connected ? (card.via === "mac" ? text.viaMac : card.account ? fill(text.connectedAs, { account: card.account }) : text.connected)
    : macOff ? text.macOff : why ? reason(why)
    : null;
  const live = card.phase === "waiting" || card.phase === "checking" || connected;
  return <section className="connection" data-variant={variant} data-phase={card.phase} aria-label={name}>
    <div className="connection-head">
      <AppMark app={app} />
      <div className="connection-text">
        <strong>{name}</strong>
        {!connected && !status && <span className="connection-promise">{text.short[app]}</span>}
        {status && <span className="connection-status" role={live ? "status" : "alert"} data-tone={connected ? "good" : card.phase === "waiting" || card.phase === "checking" ? "quiet" : "warn"}>{status}</span>}
        {connected && card.otherAccounts > 0 && <span className="connection-note">{fill(card.otherAccounts === 1 ? text.others : text.othersMany, { count: card.otherAccounts })}</span>}
        {removing === "failed" && <span className="connection-status" role="alert" data-tone="warn">{text.disconnectFailed}</span>}
        {removing === "stayed" && card.phase === "notConnected" && <span className="connection-note" role="status">{fill(text.disconnectStayed, { app: name })}</span>}
      </div>
      <div className="connection-actions">
        {card.phase === "waiting" && <button type="button" className="text-button" onClick={cancel}>{text.cancel}</button>}
        {(card.phase === "notConnected" || card.phase === "failed" || card.phase === "attention") && card.canConnect && !macOff && card.reason !== "storage" &&
          <button type="button" className={card.phase === "notConnected" ? "button primary" : "button"} disabled={busy} onClick={() => void connect()}>{card.phase === "failed" ? text.tryAgain : signInLabel}</button>}
        {(card.phase === "failed" && card.reason === "offline") && <button type="button" className="text-button" disabled={busy} onClick={() => void recheck()}>{text.recheck}</button>}
        {connected && variant === "row" && !asking && <button type="button" className="text-button" aria-label={`${text.disconnect} ${name}`} onClick={() => { setRemoving(null); setAsking(true); }}>{text.disconnect}</button>}
      </div>
    </div>
    <details className="connection-note">
      <summary>{text.details}</summary>
      <p>{text.promise[app]}</p>
      {app !== "MACCALENDAR" && <span>{text.wider}</span>}
    </details>
    {asking && <div className="connection-confirm" role="group" aria-label={`${text.disconnect} ${name}`}>
      <span>{fill(text.disconnectAsk, { app: name })}</span>
      <button type="button" className="button danger" disabled={removing === "busy"} onClick={() => void disconnect()}>{removing === "busy" ? text.disconnecting : fill(text.disconnectYes, { app: name })}</button>
      <button type="button" className="text-button" disabled={removing === "busy"} onClick={() => { setAsking(false); setRemoving(null); }}>{text.disconnectNo}</button>
    </div>}
    {footer?.({ connected, justConnected: card.justConnected })}
  </section>;
}
