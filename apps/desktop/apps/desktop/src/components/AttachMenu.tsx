import { useEffect, useRef, useState } from "react";
import { useLanguage } from "../strings/language";
import { Icon, type IconName } from "./Icon";

/** A tool that is on or off, with its keys. */
function Toggle({ icon, label, note, keys, on, onClick }: { icon: IconName; label: string; note?: string; keys: string; on: boolean; onClick: () => void }) {
  return <button type="button" role="menuitemcheckbox" aria-checked={on} className="attach-item" onClick={onClick}>
    <Icon name={icon} /><span><strong>{label}</strong>{note && <small>{note}</small>}</span>{on ? <Icon name="check" /> : <kbd>{keys}</kbd>}
  </button>;
}

// The composer's plus button: the system file picker and the tools a message rarely needs.
export function AttachMenu({ onFiles, plan, onPlan, terminal, onTerminal }: {
  onFiles?: (files: File[]) => void; plan?: boolean; onPlan?: () => void; terminal?: boolean; onTerminal?: () => void;
}) {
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
  const pick = (run: () => void) => { run(); setOpen(false); button.current?.focus(); };
  return (
    <div className="attach-menu" ref={wrapper}>
      <button ref={button} type="button" className="composer-round" aria-label={t("attachMenu")} title={t("attachMenu")}
        aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="plus" /></button>
      {open && <div className="attach-popover" role="menu" aria-label={t("attachMenu")}>
        <button type="button" role="menuitem" className="attach-item" disabled={!onFiles} onClick={() => picker.current?.click()}>
          <Icon name="note" /><span><strong>{t("attachFiles")}</strong><small>{t(onFiles ? "attachHint" : "attachUnavailable")}</small></span>
        </button>
        {onPlan && <Toggle icon="list" label={t("planMode")} note={t("planModeHint")} keys="⇧Tab" on={Boolean(plan)} onClick={() => pick(onPlan)} />}
        {onTerminal && <Toggle icon="terminal" label={t("terminal")} keys="⌘J" on={Boolean(terminal)} onClick={() => pick(onTerminal)} />}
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
