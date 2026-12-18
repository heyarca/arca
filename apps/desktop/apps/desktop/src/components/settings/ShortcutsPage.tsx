import { useEffect, useState } from "react";
import type { AdminData, KeybindingChoices } from "../../data/admin";
import { chordFor, chordLabel, chordOf, conflictFor, RESERVED_CHORDS, savable, SHORTCUTS, type ShortcutRow } from "../../data/shortcuts";
import { useLoad } from "../../data/useLoad";
import { useLanguage } from "../../strings/language";
import "../../styles/settings-admin.css";

const GROUPS: { id: ShortcutRow["group"]; label: "saGroupNavigate" | "saGroupChat" | "saGroupApp" }[] = [
  { id: "navigate", label: "saGroupNavigate" }, { id: "chat", label: "saGroupChat" }, { id: "app", label: "saGroupApp" },
];

/** Every shortcut the app reads from the one table. A row records the next chord pressed; Escape cancels. */
export function ShortcutsPage({ admin }: { admin: Pick<AdminData, "keybindings" | "setKeybinding"> }) {
  const { t } = useLanguage();
  const saved = useLoad<KeybindingChoices>(() => admin.keybindings());
  const choices = saved.value ?? {};
  const [recording, setRecording] = useState<string | null>(null);
  const [problem, setProblem] = useState<{ command: string; key: "saShortcutTaken" | "saShortcutNeedsModifier" | "saShortcutReserved" | "saSaveFailed"; other?: string } | null>(null);
  async function store(command: string, key: string | null) {
    try {
      saved.setValue(await admin.setKeybinding(command, key));
      window.dispatchEvent(new Event("arca:shortcuts-changed"));
      setProblem(null);
    } catch { setProblem({ command, key: "saSaveFailed" }); }
  }
  useEffect(() => {
    if (!recording) return;
    function onKey(event: KeyboardEvent) {
      if (event.isComposing || event.keyCode === 229) return;
      event.preventDefault(); event.stopPropagation();
      if (event.key === "Escape") { setRecording(null); return; }
      const chord = chordOf(event);
      if (!chord) return;
      const command = recording!;
      if (RESERVED_CHORDS.has(chord)) { setProblem({ command, key: "saShortcutReserved" }); return; }
      if (!savable(chord)) { setProblem({ command, key: "saShortcutNeedsModifier" }); return; }
      const clash = conflictFor(command, chord, choices);
      if (clash) { setProblem({ command, key: "saShortcutTaken", other: t(clash.label) }); return; }
      setRecording(null);
      void store(command, chord);
    }
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });
  return <>
    <p className="sa-note">{t("saShortcutsNote")}</p>
    {GROUPS.map(group => <section key={group.id} className="sa-section" aria-label={t(group.label)}>
      <h3>{t(group.label)}</h3>
      <ul className="sa-list">{SHORTCUTS.filter(r => r.group === group.id).map(row => {
        const chord = chordFor(row.command, choices);
        const changed = Object.hasOwn(choices, row.command);
        const active = recording === row.command;
        return <li key={row.command}>
          <div>{t(row.label)}{problem?.command === row.command && <small className="sa-error" role="alert">{t(problem.key).replace("{name}", problem.other ?? "")}</small>}</div>
          <button type="button" className="sa-kbd" data-recording={active} aria-label={`${t(row.label)}: ${chord ? chordLabel(chord) : t("saNoShortcut")}`}
            onClick={() => { setProblem(null); setRecording(active ? null : row.command); }}>{active ? t("saPressKeys") : chord ? chordLabel(chord) : t("saNoShortcut")}</button>
          {chord && <button type="button" className="button" onClick={() => void store(row.command, "")}>{t("saClear")}</button>}
          {changed && <button type="button" className="button" onClick={() => void store(row.command, null)}>{t("saReset")}</button>}
        </li>;
      })}</ul>
    </section>)}
    {saved.failed && !saved.value && <p className="sa-error" role="alert">{t("loadError")}</p>}
  </>;
}
