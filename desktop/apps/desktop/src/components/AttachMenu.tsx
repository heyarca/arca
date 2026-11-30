import { useEffect, useRef, useState } from "react";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

// The composer's plus button. The chat contract sends text only, so the file and image entry is
// shown with the reason it cannot attach yet instead of pretending to; it turns on when the
// engine adds attachments to sendChatMessage.
export function AttachMenu() {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  const wrapper = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    function onKey(event: KeyboardEvent) { if (event.key === "Escape") { event.preventDefault(); setOpen(false); button.current?.focus(); } }
    function onPointer(event: PointerEvent) { if (!wrapper.current?.contains(event.target as Node)) setOpen(false); }
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPointer);
    return () => { window.removeEventListener("keydown", onKey); window.removeEventListener("pointerdown", onPointer); };
  }, [open]);
  return (
    <div className="attach-menu" ref={wrapper}>
      <button ref={button} type="button" className="composer-round" aria-label={t("attachMenu")} title={t("attachMenu")}
        aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="plus" /></button>
      {open && <div className="attach-popover" role="menu" aria-label={t("attachMenu")}>
        <button type="button" role="menuitem" className="attach-item" aria-disabled="true" disabled>
          <Icon name="note" /><span><strong>{t("attachFiles")}</strong><small>{t("attachUnavailable")}</small></span>
        </button>
      </div>}
    </div>
  );
}
