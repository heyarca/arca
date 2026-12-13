import { useState } from "react";
import type { RecordingTranscription, ScribeSettings } from "../data/localMeetings";
import { requestSettingsSection } from "../data/settingsNav";
import { useLanguage } from "../strings/language";
import "../styles/scribe-options.css";

export function ScribeOptions({ read, choose, disabled }: {
  read: () => Promise<ScribeSettings>;
  choose: (choice: RecordingTranscription) => void;
  disabled?: boolean;
}) {
  const { t } = useLanguage();
  const [settings, setSettings] = useState<ScribeSettings>();
  const [failed, setFailed] = useState(false);
  const scope = settings?.scope;
  return <details className="scribe-options" onToggle={event => {
    if (!event.currentTarget.open) return;
    setSettings(undefined);
    setFailed(false);
    void read().then(setSettings, () => setFailed(true));
  }}>
    <summary>{t("meetingScribeOptions")}</summary>
    <div>
      <button type="button" className="button" disabled={disabled} onClick={event => {
        event.currentTarget.closest("details")!.open = false;
        choose({ transcription: "local" });
      }}>{t("meetingScribeKeepLocal")}</button>
      <small>{t("meetingScribeKeepLocalHelp")}</small>
      {scope && <>
        <small>{t("meetingScribeAllowOnceHelp")}</small>
        {!settings?.automatic && <button type="button" className="button" disabled={disabled} onClick={event => {
          event.currentTarget.closest("details")!.open = false;
          choose({ transcription: "allowOnce", scribeScope: scope });
        }}>{t("meetingScribeAllowOnce")}</button>}
        <button type="button" className="button" onClick={() => requestSettingsSection("autoYes")}>
          {t(settings?.automatic ? "meetingScribeManage" : "meetingScribeAlways")}
        </button>
      </>}
      {failed && <small role="status">{t("meetingLoadError")}</small>}
    </div>
  </details>;
}
