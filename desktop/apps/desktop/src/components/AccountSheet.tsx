import { useEffect, useRef } from "react";
import type { CloudProfile, DesktopData } from "../data/contract";
import type { useRelay } from "../data/useRelay";
import type { useSignIn } from "../data/useSignIn";
import { Profile } from "../screens/Profile";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/account-sheet.css";

// Account, profile and settings in one sheet, opened from the bottom-left account row (and ⌘,).
// This is the only way into Settings.
export function AccountSheet({ data, section, signIn, relay, cloudProfile, reloadCloudProfile, onClose, onOpenPeople, onOpenLibrary, transcriptionOptions, skillProjectId }: {
  data: DesktopData;
  section: "profile" | "settings";
  signIn: ReturnType<typeof useSignIn>;
  relay: ReturnType<typeof useRelay> | null;
  cloudProfile?: CloudProfile | null;
  /** Reads the saved profile again after the editor saved one. */
  reloadCloudProfile?: () => void;
  onClose: () => void;
  onOpenPeople: () => void;
  onOpenLibrary?: () => void;
  transcriptionOptions?: React.ReactNode;
  skillProjectId?: string;
}) {
  const { t } = useLanguage();
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    panel.current?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape" && !event.defaultPrevented) { event.preventDefault(); onClose(); }
    }
    window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("keydown", onKey); previous?.focus?.(); };
  }, [onClose]);
  return (
    <div className="account-sheet-scrim" onPointerDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div ref={panel} className="account-sheet" role="dialog" aria-modal="true" aria-label={t("account")} tabIndex={-1}>
        <button type="button" className="icon-button account-sheet-close" onClick={onClose} aria-label={t("closeSheet")} title={t("closeSheet")}><Icon name="close" /></button>
        <div className="account-sheet-body">
          <Profile data={data} signIn={signIn} relay={relay} cloudProfile={cloudProfile} reloadCloudProfile={reloadCloudProfile}
            initialSection={section} onOpenPeople={onOpenPeople} onOpenLibrary={onOpenLibrary} transcriptionOptions={transcriptionOptions} skillProjectId={skillProjectId} />
        </div>
      </div>
    </div>
  );
}
