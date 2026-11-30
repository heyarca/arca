import { useEffect, useState } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";

export function ChatNotificationSetting({ api }: { api: NonNullable<DesktopData["chatAlerts"]> }) {
  const { t } = useLanguage();
  const [enabled, setEnabled] = useState<boolean>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  useEffect(() => { void api.enabled().then(setEnabled, () => setError(true)); }, [api]);
  return <section className="swift-profile-section">
    <h2 className="swift-profile-section-header">{t("chatNotifications")}</h2>
    <label className="swift-profile-picker">
      <span>{t("chatNotificationToggle")}</span>
      <input type="checkbox" role="switch" checked={enabled ?? false} disabled={saving || enabled === undefined}
        onChange={async e => {
          const next = e.currentTarget.checked;
          setSaving(true); setError(false);
          try { await api.setEnabled(next); setEnabled(next); }
          catch { setError(true); }
          finally { setSaving(false); }
        }} />
    </label>
    {error && <p role="alert">{t("chatNotificationError")}</p>}
  </section>;
}
