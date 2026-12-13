import { useEffect, useState } from "react";
import type { ScreenAskData, ScreenAskStatus } from "../data/screenAsk";
import { useLanguage } from "../strings/language";

const modifierSymbols: Record<string, string> = {
  Control: "⌃", Ctrl: "⌃", Option: "⌥", Alt: "⌥", Shift: "⇧", Command: "⌘", Cmd: "⌘", CommandOrControl: "⌘",
};
const modifierOrder = ["⌃", "⌥", "⇧", "⌘"];

/// ⌃⌥⌘A, the way the menu bar spells an accelerator.
export function prettyAccelerator(value: string): string {
  const parts = value.split("+");
  const key = parts.pop() ?? "";
  const modifiers = parts.map(part => modifierSymbols[part] ?? part)
    .sort((a, b) => modifierOrder.indexOf(a) - modifierOrder.indexOf(b));
  return modifiers.join("") + key;
}

/** Settings → Ask about a screen: the explicit opt-in for the capture shortcut. */
export function ScreenAskSettings({ api }: { api: ScreenAskData }) {
  const { t } = useLanguage();
  const [status, setStatus] = useState<ScreenAskStatus | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let current = true;
    void api.status().then(value => { if (current) setStatus(value); }, () => { if (current) setFailed(true); });
    return () => { current = false; };
  }, [api]);
  const action = async (run: () => Promise<ScreenAskStatus>) => {
    setBusy(true);
    setFailed(false);
    try { setStatus(await run()); } catch { setFailed(true); } finally { setBusy(false); }
  };
  const shortcut = status ? prettyAccelerator(status.accelerator) : "";
  return <>
    {status === null ? <p className="settings-note" role="status">{t(failed ? "screenAsk.error" : "screenAsk.loading")}</p> : <>
      <section className="swift-profile-section">
        <h3>{t(status.enabled ? "screenAsk.on" : "screenAsk.off")}</h3>
        <p className="settings-note">{t("screenAsk.explain").replace("{shortcut}", shortcut)}</p>
        <p className="settings-note">{t("screenAsk.private")}</p>
        <div className="snapshot-actions">
          <button type="button" className="button primary" disabled={busy}
            onClick={() => void action(status.enabled ? api.disable : api.enable)}>{t(status.enabled ? "screenAsk.disable" : "screenAsk.enable")}</button>
        </div>
      </section>
      {status.enabled && !status.registered && <section className="swift-profile-section">
        <p role="alert" className="settings-note">{t("screenAsk.conflict").replace("{shortcut}", shortcut)}</p>
        <div className="snapshot-actions">
          <button type="button" className="button" disabled={busy} onClick={() => void action(api.enable)}>{t("screenAsk.tryAgain")}</button>
        </div>
      </section>}
      {status.permission === "required" && <section className="swift-profile-section">
        <p role="status" className="settings-note">{t("screenAsk.permissionRequired")}</p>
        <div className="snapshot-actions">
          <button type="button" className="button" disabled={busy}
            onClick={() => void action(async () => { await api.openPermissionSettings(); return api.status(); })}>{t("screenAsk.systemSettings")}</button>
          <button type="button" className="button" disabled={busy}
            onClick={() => void action(api.status)}>{t("screenAsk.recheckPermission")}</button>
        </div>
      </section>}
      {failed && <p role="alert">{t("screenAsk.error")}</p>}
    </>}
  </>;
}
