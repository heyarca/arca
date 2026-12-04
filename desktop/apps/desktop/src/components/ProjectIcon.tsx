import { useEffect, useState } from "react";
import type { ChatProject, ProjectIcon as Icon } from "../data/contract";
import { iconColor, monogram } from "../data/threadCards";
import { useLanguage } from "../strings/language";

// T3's project icon colors (Tailwind 500s); the engine accepts these names only.
export const ICON_COLORS: Record<string, string> = {
  gray: "#6b7280", red: "#ef4444", orange: "#f97316", amber: "#f59e0b", yellow: "#eab308", lime: "#84cc16",
  green: "#22c55e", emerald: "#10b981", teal: "#14b8a6", cyan: "#06b6d4", sky: "#0ea5e9", blue: "#3b82f6",
  indigo: "#6366f1", violet: "#8b5cf6", purple: "#a855f7", fuchsia: "#d946ef", pink: "#ec4899", rose: "#f43f5e",
};

/** The glyph a project shows: its emoji or monogram, else nothing (the caller draws the default). */
export function ProjectGlyph({ icon }: { icon?: Icon | null }) {
  if (!icon) return null;
  if (icon.kind === "emoji") return <span className="project-icon" aria-hidden="true">{icon.emoji}</span>;
  return <span className="project-icon" data-mono aria-hidden="true" style={{ background: ICON_COLORS[icon.color] ?? ICON_COLORS.gray }}>{icon.text}</span>;
}

/** Loads a project's own logo once (null while looking or when it has none). */
export function useProjectLogo(project: ChatProject | undefined, find?: (project: ChatProject) => Promise<string | null>) {
  const [logo, setLogo] = useState<{ key: string; url: string | null } | null>(null);
  const key = project && !project.projectIcon && find ? `${project.id}\u0000${project.workspaceRoot}` : null;
  useEffect(() => {
    if (!key || !project || !find) return;
    let live = true;
    void find(project).then((url) => { if (live) setLogo({ key, url }); });
    return () => { live = false; };
  }, [key]); // The key names the project and its folder.
  return logo?.key === key ? logo.url : null;
}

/**
 * A project's icon, never blank: the icon the person chose, else the project's own logo file, else a
 * monogram on a color hashed from its id. Nothing is saved; the chosen icon stays in project settings.
 */
export function ProjectBadge({ id, title, icon, logo, size = 18 }: { id: string | null; title: string | null; icon?: Icon | null; logo?: string | null; size?: number }) {
  const [broken, setBroken] = useState<string | null>(null);
  const style = { width: size, height: size, flexBasis: size, fontSize: Math.round(size * 0.5) };
  if (!id && !title) return <span className="project-icon" data-none aria-hidden="true" style={style} />;
  if (icon?.kind === "emoji") return <span className="project-icon" aria-hidden="true" style={{ ...style, fontSize: Math.round(size * 0.72) }}>{icon.emoji}</span>;
  if (icon?.kind === "monogram") return <span className="project-icon" data-mono aria-hidden="true" style={{ ...style, background: ICON_COLORS[icon.color] ?? ICON_COLORS.gray }}>{icon.text}</span>;
  if (logo && broken !== logo) return <img className="project-icon" data-logo alt="" aria-hidden="true" src={logo} style={style} onError={() => setBroken(logo)} />;
  const text = monogram(title ?? id ?? "");
  return <span className="project-icon" data-mono data-auto aria-hidden="true"
    style={{ ...style, background: iconColor(id ?? title ?? ""), fontSize: Math.round(size * (text.length > 1 ? 0.44 : 0.52)) }}>{text}</span>;
}

/** What was typed becomes an icon: letters or digits are a monogram in the chosen color, anything else an emoji. */
export function iconFromInput(value: string, color: string): Icon | null {
  const text = value.trim();
  if (!text) return null;
  if (/^[\p{L}\p{N}]{1,4}$/u.test(text)) return { kind: "monogram", text, color };
  return [...text].length <= 8 && !/\p{L}|\p{N}/u.test(text) ? { kind: "emoji", emoji: text } : null;
}

export function IconPicker({ current, onApply, onReset, onClose }: {
  current?: Icon | null; onApply: (icon: Icon) => void; onReset: () => void; onClose: () => void;
}) {
  const { t } = useLanguage();
  const [value, setValue] = useState(current ? (current.kind === "emoji" ? current.emoji : current.text) : "");
  const [color, setColor] = useState(current?.kind === "monogram" ? current.color : "orange");
  const icon = iconFromInput(value, color);
  return <form className="thread-confirm project-icon-picker" aria-label={t("projectIconChange")}
    onSubmit={(event) => { event.preventDefault(); if (icon) onApply(icon); }}>
    <input className="thread-rename" aria-label={t("projectIconField")} placeholder={t("projectIconField")} value={value} autoFocus maxLength={8}
      onChange={(event) => setValue(event.target.value)} onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); onClose(); } }} />
    <div className="project-icon-colors" role="radiogroup" aria-label={t("projectIconColor")}>
      {Object.entries(ICON_COLORS).map(([name, hex]) => <button key={name} type="button" role="radio" aria-checked={color === name} aria-label={name}
        data-on={color === name || undefined} style={{ background: hex }} onClick={() => setColor(name)} />)}
    </div>
    <div>
      <button type="button" className="button" onClick={onReset}>{t("projectIconReset")}</button>
      <button type="submit" className="button primary" disabled={!icon}>{t("projectIconApply")}</button>
    </div>
  </form>;
}
