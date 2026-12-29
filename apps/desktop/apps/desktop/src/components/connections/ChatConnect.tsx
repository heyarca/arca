import { useRef, useState } from "react";
import type { DesktopData } from "../../data/contract";
import type { AppId } from "../../data/connections";
import { useLanguage } from "../../strings/language";
import { ConnectionCard } from "./ConnectionCard";
import { fill, words } from "./words";

const KEY = "arcaConnectResumed";
/** The messages whose request already went on, so a re-draw or a restart never asks twice. */
function resumed(id: string, add?: boolean): boolean {
  let seen: string[] = [];
  try { seen = JSON.parse(localStorage.getItem(KEY) ?? "[]") as string[]; } catch { /* nothing kept */ }
  if (add && !seen.includes(id)) {
    try { localStorage.setItem(KEY, JSON.stringify([...seen, id].slice(-50))); } catch { /* asked again next time */ }
  }
  return seen.includes(id);
}

/**
 * The card under Arca's sentence "I need your calendar for that". Once the app is connected in this
 * window, the person's earlier request goes on by itself, once: a message in their name that says so,
 * which they see in the chat. If that could not be sent, or the app was connected somewhere else
 * first, one button does it.
 */
export function ChatConnect({ data, app, messageId, latest, respond }: {
  data: DesktopData; app: AppId; messageId: string; latest: boolean;
  /** Sends a message as the person; false when it could not be sent. */
  respond: (text: string) => Promise<boolean>;
}) {
  const { lang } = useLanguage();
  const text = words[lang];
  const [went, setWent] = useState(() => resumed(messageId));
  const going = useRef(false);
  if (!data.connections) return null;
  const goOn = async (source: AppId) => {
    if (!latest || going.current || resumed(messageId)) return;
    going.current = true;
    let sent = false;
    try { sent = await respond(fill(text.resumeText, { app: text.app[source] })); } catch { sent = false; }
    if (sent) { resumed(messageId, true); setWent(true); } else going.current = false;
  };
  const sources: AppId[] = app === "GOOGLECALENDAR" ? [app, "MACCALENDAR"] : [app];
  const api = data.connections;
  return <>{sources.map(source => <ConnectionCard key={source} api={api} app={source} variant="chat" openLink={url => data.openMarkdownLink(url)} focusApp={data.focusApp}
    onConnected={() => void goOn(source)}
    footer={({ connected }) => connected && !went
      ? <div className="connection-resume"><button type="button" className="button primary" disabled={!latest} onClick={() => void goOn(source)}>{text.resume}</button></div> : null} />)}</>;
}
