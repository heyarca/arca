import { useEffect, useState } from "react";
import type { DesktopData } from "../data/contract";
import type { SnapshotData, SnapshotDay } from "../data/snapshots";
import { useLanguage } from "../strings/language";
import { Select, SelectItem } from "./Select";
import "../styles/screen-snapshots.css";

/** What screen snapshots add up to: the apps and projects a day went to. Project titles are matched against window titles. */
export function SnapshotInsights({ api, listProjects }: { api: SnapshotData; listProjects?: DesktopData["listProjects"] }) {
  const { lang, t } = useLanguage();
  const [days, setDays] = useState<SnapshotDay[]>([]);
  const [selected, setSelected] = useState("");
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    let current = 0;
    const load = () => {
      const id = ++current;
      void api.status().then(async status => {
        if (id !== current) return;
        const show = Boolean(status && (status.mode !== "off" || status.bytes > 0));
        const projects = show && listProjects ? await listProjects().catch(() => []) : [];
        const data = show ? await api.days(projects.map(project => project.title)) : [];
        if (id === current) { setVisible(show); setDays(data); }
      }).catch(() => { if (id === current) { setVisible(false); setDays([]); } });
    };
    const unsubscribe = api.onChange(load);
    load();
    return () => { current++; unsubscribe(); };
  }, [api, listProjects]);

  if (!visible) return null;
  const day = days.find(value => value.day === selected) ?? days[0];
  const duration = (seconds: number) => new Intl.NumberFormat(lang, {
    style: "unit", unit: "minute", maximumFractionDigits: 1,
  }).format(seconds / 60);
  const date = (value: string) => new Intl.DateTimeFormat(lang, { dateStyle: "medium", timeZone: "UTC" })
    .format(new Date(value + "T12:00:00Z"));

  return <section className="swift-profile-section snapshot-section" aria-label={t("snapshots.insights")}>
    <div className="snapshot-insights-heading">
      <h3>{t("snapshots.insights")}</h3>
      {day && <Select aria-label={t("snapshots.day")} selectedKey={day.day} onSelectionChange={key => setSelected(String(key))}>
        {days.map(value => <SelectItem id={value.day} key={value.day}>{date(value.day)}</SelectItem>)}
      </Select>}
    </div>
    {day ? <>
      <p className="settings-note">{t("snapshots.estimate")}</p>
      <div className="snapshot-insights-grid">
        {[{ title: t("snapshots.apps"), rows: day.apps }, { title: t("snapshots.projects"), rows: day.projects }]
          .map(({ title, rows }) => <div key={title}>
            <h4>{title}</h4>
            {rows.length ? <ul className="snapshot-rows">{rows.slice(0, 5).map(({ name, seconds }) => <li key={name}>
              <span>{name}</span>
              <span>{duration(seconds)}</span>
            </li>)}</ul> : <p className="settings-note">{t("snapshots.noProjects")}</p>}
          </div>)}
      </div>
    </> : <p className="settings-note">{t("snapshots.noActivity")}</p>}
  </section>;
}
