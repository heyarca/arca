import { useAppearance } from "../../design/appearance";
import { CODE_SIZES, DEFAULT_TYPOGRAPHY, ZOOMS, type Typography } from "../../design/typography";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { Select, SelectItem } from "../Select";
import "../../styles/settings-admin.css";

const CODE_FAMILIES: { id: Typography["codeFamily"]; label: StringKey }[] = [
  { id: "system", label: "saFontSystemMono" }, { id: "sfmono", label: "saFontSfMono" }, { id: "menlo", label: "saFontMenlo" }, { id: "monaco", label: "saFontMonaco" },
];

/** Text size, fonts and motion. Each change applies at once and is kept on this Mac. */
export function TypographySection() {
  const { t } = useLanguage();
  const { typography, setTypography } = useAppearance();
  const set = (patch: Partial<Typography>) => setTypography({ ...typography, ...patch });
  const select = <K extends keyof Typography>(label: StringKey, key: K, options: { value: Typography[K]; text: string }[], parse: (raw: string) => Typography[K]) =>
    <div className="sa-row"><span>{t(label)}</span>
      <Select aria-label={t(label)} selectedKey={String(typography[key])} onSelectionChange={next => set({ [key]: parse(String(next)) } as Partial<Typography>)}>
        {options.map(o => <SelectItem key={String(o.value)} id={String(o.value)}>{o.text}</SelectItem>)}</Select></div>;
  return <section className="sa-section" aria-label={t("saText")}>
    <h3>{t("saText")}</h3>
    {select("saInterfaceSize", "zoom", ZOOMS.map(z => ({ value: z, text: `${z}%` })), Number)}
    {select("saInterfaceFont", "family", [{ value: "arca", text: t("saFontArca") }, { value: "system", text: t("saFontSystem") }], raw => raw as Typography["family"])}
    {select("saCodeSize", "codeSize", CODE_SIZES.map(size => ({ value: size, text: `${size}px` })), Number)}
    {select("saTerminalSize", "terminalSize", CODE_SIZES.map(size => ({ value: size, text: `${size}px` })), Number)}
    {select("saCodeFont", "codeFamily", CODE_FAMILIES.map(f => ({ value: f.id, text: t(f.label) })), raw => raw as Typography["codeFamily"])}
    <label className="sa-row"><span>{t("saReduceMotion")}<small>{t("saReduceMotionNote")}</small></span>
      <input type="checkbox" role="switch" aria-label={t("saReduceMotion")} checked={typography.motion === "reduced"} onChange={event => set({ motion: event.currentTarget.checked ? "reduced" : "system" })} /></label>
    <div className="sa-actions"><button type="button" className="button" disabled={JSON.stringify(typography) === JSON.stringify(DEFAULT_TYPOGRAPHY)} onClick={() => setTypography(DEFAULT_TYPOGRAPHY)}>{t("saResetText")}</button></div>
    <p className="sa-note">{t("saCodePreview")}</p>
  </section>;
}
