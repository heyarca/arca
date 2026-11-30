import { useEffect, useRef, useState } from "react";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

// The composer's plus button: the system file picker. Only the files picked here are read.
export function AttachMenu({ onFiles }: { onFiles?: (files: File[]) => void }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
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
        <button type="button" role="menuitem" className="attach-item" disabled={!onFiles} onClick={() => picker.current?.click()}>
          <Icon name="note" /><span><strong>{t("attachFiles")}</strong><small>{t(onFiles ? "attachHint" : "attachUnavailable")}</small></span>
        </button>
      </div>}
      <input ref={picker} type="file" multiple hidden tabIndex={-1} aria-hidden="true" onChange={(event) => {
        const files = [...(event.currentTarget.files ?? [])];
        event.currentTarget.value = "";
        setOpen(false);
        if (files.length) onFiles?.(files);
      }} />
    </div>
  );
}
