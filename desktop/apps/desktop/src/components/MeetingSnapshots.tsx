import { useState } from "react";
import type { MeetingSnapshot } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import { ImagePreview } from "./Attachments";

const stamp = (ms: number) => Math.floor(ms / 60000) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0");

/** The meeting window as it looked during the recording: a strip of local snapshots at their times. */
export function MeetingSnapshots({ items, src, onDelete }: {
  items: MeetingSnapshot[];
  src: (atMs: number) => string;
  onDelete?: () => Promise<void>;
}) {
  const { t } = useLanguage();
  const [open, setOpen] = useState<MeetingSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  if (!items.length) return null;
  const label = (item: MeetingSnapshot) => t("meetingSnapshotOpen").replace("{time}", stamp(item.atMs));
  return (
    <section className="swiftLib-card meeting-snapshots" aria-label={t("meetingSnapshots")}>
      <div className="meeting-snapshots-head">
        <h3>{t("meetingSnapshots")}</h3>
        {onDelete && (
          <button type="button" className="meeting-citation" disabled={busy} onClick={async () => {
            setBusy(true); setFailed(false);
            try { await onDelete(); } catch { setFailed(true); } finally { setBusy(false); }
          }}>{t("meetingSnapshotsDelete")}</button>
        )}
      </div>
      <ol className="meeting-snapshots-strip">
        {items.map((item) => (
          <li key={item.atMs}>
            <button type="button" aria-label={label(item)} title={item.text || undefined} onClick={() => setOpen(item)}>
              <img src={src(item.atMs)} alt="" loading="lazy" />
              <small>{stamp(item.atMs)}</small>
            </button>
          </li>
        ))}
      </ol>
      <small>{t("meetingSnapshotsNote")}</small>
      {failed && <p role="alert">{t("meetingSnapshotsDeleteFailed")}</p>}
      {open && <ImagePreview url={src(open.atMs)} name={label(open)} onClose={() => setOpen(null)} />}
    </section>
  );
}
