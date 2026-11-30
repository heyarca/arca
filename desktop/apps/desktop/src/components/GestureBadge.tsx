import { ARCA_STATUS_EMOJI, STATUS_LABELS } from "../data/brain";
import type { ArcaStatus } from "../data/brain";
import { useLanguage } from "../strings/language";
import "../styles/gestures.css";

// ARCA status emoji on messages (RELATIONSHIP-OS.md): 👀 received, 🧠 remembered,
// ⚡ started, ✅ done, ✋ awaiting approval. The caller keeps the newest seq —
// the badge only carries it for reconciliation.
export function GestureBadge({ status, seq }: { status: ArcaStatus; seq?: number }) {
  const { lang } = useLanguage();
  const label = STATUS_LABELS[status][lang];
  return (
    <span className="gesture-badge" role="img" aria-label={label} data-status={status} data-seq={seq} title={label}>
      {ARCA_STATUS_EMOJI[status]}
    </span>
  );
}
