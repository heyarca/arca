import { SEASONS, useSeasonal } from "../../data/season";
import type { SeasonChoice } from "../../data/season";
import { useSeasonalCopy } from "../../strings/seasonalCopy";
import { Select, SelectItem } from "../Select";
import "../../styles/settings-admin.css";

/** Settings → General → Appearance: the seasonal effect's switch and a season override. Each change applies at once and is kept on this Mac. */
export function SeasonalSection() {
  const copy = useSeasonalCopy();
  const { prefs, setPrefs } = useSeasonal();
  return <section className="sa-section" aria-label={copy("appearance")}>
    <h3>{copy("appearance")}</h3>
    <label className="sa-row"><span>{copy("effects")}<small>{copy("effectsNote")}</small></span>
      <input type="checkbox" role="switch" aria-label={copy("effects")} checked={prefs.on} onChange={event => setPrefs({ on: event.currentTarget.checked })} /></label>
    <div className="sa-row"><span>{copy("season")}</span>
      <Select aria-label={copy("season")} selectedKey={prefs.choice} isDisabled={!prefs.on} onSelectionChange={key => setPrefs({ choice: key as SeasonChoice })}>
        {(["auto", ...SEASONS] as const).map(id => <SelectItem key={id} id={id}>{copy(id)}</SelectItem>)}
      </Select></div>
  </section>;
}
