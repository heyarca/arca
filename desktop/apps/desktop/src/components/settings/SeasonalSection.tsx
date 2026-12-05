import { SEASONS, useSeasonal } from "../../data/season";
import type { SeasonChoice } from "../../data/season";
import { useSeasonalCopy } from "../../strings/seasonalCopy";
import "../../styles/settings-admin.css";

/** Settings → General → Appearance: the seasonal effect's switch and a season override. Each change applies at once and is kept on this Mac. */
export function SeasonalSection() {
  const copy = useSeasonalCopy();
  const { prefs, setPrefs } = useSeasonal();
  return <section className="sa-section" aria-label={copy("appearance")}>
    <h3>{copy("appearance")}</h3>
    <label className="sa-row"><span>{copy("effects")}<small>{copy("effectsNote")}</small></span>
      <input type="checkbox" role="switch" aria-label={copy("effects")} checked={prefs.on} onChange={event => setPrefs({ on: event.currentTarget.checked })} /></label>
    <label className="sa-row"><span>{copy("season")}</span>
      <select aria-label={copy("season")} value={prefs.choice} disabled={!prefs.on} onChange={event => setPrefs({ choice: event.currentTarget.value as SeasonChoice })}>
        {(["auto", ...SEASONS] as const).map(id => <option key={id} value={id}>{copy(id)}</option>)}
      </select></label>
  </section>;
}
