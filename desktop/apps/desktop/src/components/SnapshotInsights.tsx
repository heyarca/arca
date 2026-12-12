import { useEffect, useState } from "react";
import type { SnapshotData, SnapshotDay } from "../data/snapshots";
import { useLanguage } from "../strings/language";
import { Select, SelectItem } from "./Select";
import "../styles/screen-snapshots.css";

export function SnapshotInsights({ api, projectNames }: { api: SnapshotData; projectNames: string[] }) {
  const { lang, t } = useLanguage();
  const [days, setDays] = useState<SnapshotDay[]>([]);
  const [selected, setSelected] = useState("");
  const [visible, setVisible] = useState(false);
  const names = JSON.stringify(projectNames);
  useEffect(() => {
    let current = 0;
    const load = () => {
      const id = ++current;
      void api.status().then(async status => {
        if (id !== current) return;
        const show = Boolean(status && (status.mode !== "off" || status.bytes > 0));
        const projects: string[] = JSON.parse(names);
        const data = show ? await api.days(projects) : [];
        if (id === current) { setVisible(show); setDays(data); }
      }).catch(() => { if (id === current) { setVisible(false); setDays([]); } });
    };
    const unsubscribe = api.onChange(load);
    load();
    return () => { current++; unsubscribe(); };
  }, [api, names]);

  if (!visible) return null;
  const day = days.find(value => value.day === selected) ?? days[0];
  const duration = (seconds: number) => new Intl.NumberFormat(lang, {
    style: "unit", unit: "minute", maximumFractionDigits: 1,
  }).format(seconds / 60);
  const date = (value: string) => new Intl.DateTimeFormat(lang, { dateStyle: "medium", timeZone: "UTC" })
    .format(new Date(value + "T12:00:00Z"));

  return <section className="insights-panel snapshot-insights" aria-label={t("snapshots.insights")}>
    <div className="snapshot-insights-heading">
      <h2>{t("snapshots.insights")}</h2>
      {day && <Select aria-label={t("snapshots.day")} selectedKey={day.day} onSelectionChange={key => setSelected(String(key))}>
        {days.map(value => <SelectItem id={value.day} key={value.day}>{date(value.day)}</SelectItem>)}
      </Select>}
    </div>
    {day ? <>
      <p className="settings-note">{t("snapshots.estimate")}</p>
      <div className="snapshot-insights-grid">
        {[{ title: t("snapshots.apps"), rows: day.apps }, { title: t("snapshots.projects"), rows: day.projects }]
          .map(({ title, rows }) => <div key={title}>
            <h3>{title}</h3>
            {rows.length ? <ul className="insights-rows">{rows.slice(0, 5).map(({ name, seconds }) => <li key={name}>
              <span className="insights-row-name">{name}</span>
              <span className="insights-row-meta">{duration(seconds)}</span>
            </li>)}</ul> : <p className="settings-note">{t("snapshots.noProjects")}</p>}
          </div>)}
      </div>
    </> : <p className="settings-note">{t("snapshots.noActivity")}</p>}
  </section>;
}
