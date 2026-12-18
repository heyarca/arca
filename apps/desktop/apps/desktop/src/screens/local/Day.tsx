import { useState } from "react";
import { Icon } from "../../components/Icon";
import { useLanguage } from "../../strings/language";
import { CardTitle, InfoCard, InsetPill, ListCard, RoundButton, TitlePill } from "./Chrome";
import { addDays, clockTime, dayDuration, isSameDay, localized, mediumDate, monthDay, pillDate, shortTime, startOfDay } from "./format";
import dayChartGlyph from "./assets/MacDayChart.svg?no-inline";
import dayClockGlyph from "./assets/MacDayClock.svg?no-inline";
import dayScreensGlyph from "./assets/MacDayScreens.svg?no-inline";
import daySunriseGlyph from "./assets/MacDaySunrise.svg?no-inline";
import "../../styles/swift-local.css";

/** One app row of "Where your time went", mirroring DayLogAppSummary. */
export type DayAppSummary = {
  id: string;
  appName: string;
  minutes: number;
  seconds: number;
  lastActiveAt: string;
};

/** One saved wrap-up row, mirroring the Library RecordingSession digest. */
export type DayWrapUp = { id: string; title: string; createdAt: string };

export type DayTrackerState = {
  enabled: boolean;
  permissionNeeded: boolean;
  intervalMinutes: number;
  digestHour: number;
};

/**
 * Optional typed view data for synthetic previews. The day tracker has no
 * desktop backend yet, so production renders without this prop: the page keeps
 * the full Swift anatomy but shows dashes and disabled actions instead of a
 * fabricated empty personal store.
 */
export type DayViewData = {
  tracker: DayTrackerState;
  summaries: DayAppSummary[];
  snapshots: number;
  wrapUps: DayWrapUp[];
  generating?: boolean;
  loading?: boolean;
  message?: string | null;
};

export function Day({ data, onOpenSession }: {
  data?: DayViewData | null;
  onOpenSession?: (wrapUp: DayWrapUp) => void;
}) {
  const { lang, t } = useLanguage();
  const [date, setDate] = useState(() => startOfDay(new Date()));
  const today = startOfDay(new Date());
  const isToday = isSameDay(date, today);
  const tracker = data?.tracker ?? { enabled: false, permissionNeeded: false, intervalMinutes: 0, digestHour: 21 };
  const summaries = isToday ? data?.summaries ?? [] : [];
  const snapshots = isToday ? data?.snapshots ?? 0 : 0;
  const wrapUps = data?.wrapUps ?? [];
  const loading = data?.loading ?? false;
  const generating = data?.generating ?? false;
  const statusText = !isToday ? mediumDate(date, lang)
    : tracker.permissionNeeded ? t("localUi.dayAllowScreenRecording")
    : tracker.enabled ? t("localUi.dayRecording")
    : t("localUi.dayTrackerOff");

  function moveDay(offset: number) {
    const next = addDays(date, offset);
    if (next > today) return;
    setDate(startOfDay(next));
  }

  const readyHour = new Date(date);
  readyHour.setHours(tracker.digestHour, 0, 0, 0);
  const unavailableReason = t("localUi.gapUnavailableAction");

  return (
    <div className="local-ui-screen">
      <header className="local-ui-header">
        <div className="local-ui-header-wing" />
        <TitlePill>{pillDate(date, lang)}</TitlePill>
        <div className="local-ui-header-wing local-ui-header-wing-end">
          <RoundButton name="chevron-left" label={t("localUi.dayPreviousDay")} onClick={() => moveDay(-1)} />
          <RoundButton name="chevron-right" label={t("localUi.dayNextDay")} disabled={isToday}
            onClick={() => moveDay(1)} />
        </div>
      </header>
      <div className="local-ui-scroll">
        <div className="local-ui-day-status">
          <span className={`local-ui-status-dot local-ui-dot-${tracker.permissionNeeded ? "attention" : tracker.enabled ? "live" : "mute"}`} />
          <strong>{statusText}</strong>
          {isToday && tracker.enabled && (
            <span className="local-ui-muted">{localized(t("localUi.dayScreenCheckInterval"), { minutes: String(tracker.intervalMinutes) })}</span>
          )}
          {!tracker.enabled && (
            <button type="button" className="local-ui-link-button" disabled title={t("localUi.gapTrackerEngine")}
              aria-description={t("localUi.gapTrackerEngine")}>{t("localUi.dayTurnOn")}</button>
          )}
        </div>
        {data
          ? data.message
            ? <p className="local-ui-message"><Icon name="offline" /><span>{data.message}</span></p>
            : null
          : <p className="local-ui-message"><Icon name="offline" /><span>{t("localUi.dayUnavailableStatus")}</span></p>}
        <div className="local-ui-columns">
          <div className="local-ui-column">
            <InfoCard>
              <CardTitle glyph={<img alt="" aria-hidden className="local-ui-glyph local-ui-glyph-20" src={dayChartGlyph} />}
                title={t("localUi.dayTimeTitle")} detail={isToday ? t("localUi.dayToday") : null} />
              {loading
                ? null
                : <p className="local-ui-detail-text">{localized(t("localUi.dayTotalOnMac"), {
                    duration: data ? dayDuration(t, summaries.reduce((total, row) => total + row.seconds, 0) / 60) : "—",
                  })}</p>}
              {loading ? <p className="local-ui-detail-text">{t("loading")}</p>
                : summaries.length === 0
                  ? <p className="local-ui-empty-line">{t("localUi.dayTimeEmpty")}</p>
                  : <TimeBreakdown summaries={summaries} lang={lang} t={t} />}
            </InfoCard>
            <ListCard>
              <div className="local-ui-list-head">
                <CardTitle glyph={<img alt="" aria-hidden className="local-ui-glyph local-ui-glyph-20" src={dayClockGlyph} />}
                  title={t("localUi.dayWrapUpsTitle")} />
              </div>
              {wrapUps.length === 0
                ? <p className="local-ui-empty-line local-ui-list-empty">{t("localUi.dayWrapUpsEmpty")}</p>
                : <div className="local-ui-list-rows">
                    {wrapUps.map((wrapUp, index) => (
                      <div key={wrapUp.id} className="local-ui-list-item">
                        <button type="button" className="local-ui-wrapup-row" title={wrapUp.title}
                          disabled={!onOpenSession} aria-description={onOpenSession ? undefined : unavailableReason}
                          onClick={() => onOpenSession?.(wrapUp)}>
                          <img alt="" aria-hidden className="local-ui-glyph local-ui-glyph-18" src={daySunriseGlyph} />
                          <span className="local-ui-wrapup-main">
                            <span className="local-ui-wrapup-title">{wrapUp.title}</span>
                            <span className="local-ui-wrapup-meta">{localized(t("localUi.wrapupMeta"), { day: monthDay(new Date(wrapUp.createdAt), lang), time: clockTime(new Date(wrapUp.createdAt), lang) })}</span>
                          </span>
                          <span className="local-ui-chevron"><Icon name="chevron" /></span>
                        </button>
                        {index < wrapUps.length - 1 && <div className="local-ui-row-separator" />}
                      </div>
                    ))}
                    <div className="local-ui-list-tail" />
                  </div>}
            </ListCard>
          </div>
          <div className="local-ui-column">
            <InfoCard>
              <CardTitle glyph={<img alt="" aria-hidden className="local-ui-glyph local-ui-glyph-20" src={dayScreensGlyph} />}
                title={t("localUi.dayScreensTitle")}
                detail={loading || !data ? null : isToday ? localized(t("localUi.dayScreensCountToday"), { count: String(snapshots) }) : String(snapshots)} />
              {loading
                ? <p className="local-ui-detail-text">{t("loading")}</p>
                : snapshots === 0
                  ? <p className="local-ui-empty-line">{tracker.permissionNeeded ? t("localUi.dayScreensEmptyPermission") : t("localUi.dayScreensEmpty")}</p>
                  : <div className="local-ui-snapshot-grid" aria-hidden="true">
                      {Array.from({ length: Math.min(snapshots, 6) }, (_, index) => <div key={index} className="local-ui-snapshot-tile" />)}
                    </div>}
              <p className="local-ui-detail-text">{t("localUi.dayScreensRetention")}</p>
            </InfoCard>
            {isToday && (
              <section className="local-ui-action-card">
                <div className="local-ui-card-title local-ui-card-title-muted">
                  <img alt="" aria-hidden className="local-ui-glyph local-ui-glyph-18" src={daySunriseGlyph} />
                  <h3>{t("localUi.dayTodaySoFar")}</h3>
                </div>
                <InsetPill disabled={generating || !tracker.enabled} disabledReason={t("localUi.gapTrackerEngine")}>
                  {generating
                    ? <span>{t("localUi.dayWrappingUp")}</span>
                    : !tracker.enabled
                      ? <span>{t("localUi.dayTrackerOffTurnOn")}</span>
                      : <span><span className="local-ui-muted">{localized(t("localUi.dayReadyAt"), { time: shortTime(readyHour, lang) })}</span> {t("localUi.dayWrapUpToday")}</span>}
                </InsetPill>
              </section>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

function TimeBreakdown({ summaries, lang, t }: {
  summaries: DayAppSummary[];
  lang: ReturnType<typeof useLanguage>["lang"];
  t: ReturnType<typeof useLanguage>["t"];
}) {
  const top = summaries.slice(0, 8);
  const total = Math.max(top.reduce((sum, row) => sum + row.seconds, 0), 1);
  return (
    <>
      <div className="local-ui-stacked-bar">
        {top.map((row) => (
          <span key={row.id} className="local-ui-bar-segment local-ui-speaker-color" data-speaker={top.indexOf(row) % 8}
            style={{ flexGrow: row.seconds / total }} title={`${row.appName} · ${dayDuration(t, row.minutes)}`} />
        ))}
      </div>
      <div>
        {top.map((row, index) => (
          <div key={row.id} className="local-ui-app-row" title={row.appName}>
            <span className="local-ui-speaker-dot local-ui-speaker-color" data-speaker={index % 8} />
            <span className="local-ui-app-name">{row.appName}</span>
            <span className="local-ui-app-minutes">{dayDuration(t, row.minutes)}</span>
            <span className="local-ui-app-time">{clockTime(new Date(row.lastActiveAt), lang)}</span>
          </div>
        ))}
      </div>
    </>
  );
}
