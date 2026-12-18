import { useEffect, useRef, useState } from "react";
import type { LocalMeetings, RecordingTranscription, ScribeSettings } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import "../styles/scribe-options.css";

/** This choice applies only to the action started here. It never changes Auto Yes. */
export function ScribeOptions({ read, importWav, onImported, start }: {
  read: () => Promise<ScribeSettings>;
  importWav: LocalMeetings["import"];
  onImported: (id: string) => void;
  start?: (choice: RecordingTranscription) => void;
}) {
  const { t } = useLanguage();
  const [settings, setSettings] = useState<ScribeSettings>();
  const [failed, setFailed] = useState(false);
  const [cloud, setCloud] = useState(false);
  const [importing, setImporting] = useState(false);
  const [importFailed, setImportFailed] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    let current = true;
    void read().then(result => { if (current) setSettings(result); }, () => { if (current) setFailed(true); });
    return () => { current = false; mounted.current = false; };
  }, [read]);

  const scope = settings?.scope;
  const choice: RecordingTranscription = cloud && scope ? { transcription: "allowOnce", scribeScope: scope } : { transcription: "local" };
  async function importFile(file: File) {
    setCloud(false);
    setImporting(true);
    setImportFailed(false);
    try {
      const id = await importWav(file, choice);
      if (mounted.current) onImported(id);
    } catch {
      if (mounted.current) setImportFailed(true);
    } finally {
      if (mounted.current) setImporting(false);
    }
  }
  return <section className="swift-profile-section scribe-options" aria-label={t("meetingScribeOptions")}>
    <h3 className="swift-profile-section-header">{t("meetingScribeOptions")}</h3>
    <p>{t("meetingScribeOnceHint")}</p>
    <label><input type="radio" name="transcription" checked={!cloud} disabled={importing} onChange={() => setCloud(false)} />
      <span>{t("meetingScribeKeepLocal")}<small>{t("meetingScribeKeepLocalHelp")}</small></span>
    </label>
    {scope && <label><input type="radio" name="transcription" checked={cloud} disabled={importing} onChange={() => setCloud(true)} />
      <span>{t("meetingScribeAllowOnce")}<small>{t("meetingScribeAllowOnceHelp")}</small></span>
    </label>}
    {failed && <small role="alert">{t("meetingLoadError")}</small>}
    <div className="actions">
      <button type="button" className="button primary" disabled={importing || !start} onClick={() => {
        setCloud(false);
        start?.(choice);
      }}>{t("meetingScribeStart")}</button>
      <button type="button" className="button" disabled={importing} onClick={() => input.current?.click()}>{t("meetingImport")}</button>
      <input ref={input} type="file" hidden accept=".wav,audio/wav" onChange={event => {
        const file = event.currentTarget.files?.[0];
        event.currentTarget.value = "";
        if (file) void importFile(file);
      }} />
    </div>
    {importFailed && <small role="alert">{t("meetingImportError")}</small>}
  </section>;
}
