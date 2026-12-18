import { useState } from "react";
import type { ReactNode } from "react";
import { useLanguage } from "../../strings/language";
import { localized, mealTime, relativeAgo, vitalsDuration } from "./format";
import {
  bucketLabel, craftedStressTint, craftedTint, dominantBucket, focusDepthLabel,
  focusNarrative, hasLedgerContent, nextFocusWindow, readinessLabel, sleepLabel, stressLabel,
} from "./vitals";
import type { FocusWindowData } from "./vitals";
import { LocalSymbol, StepDot } from "./symbols";
import type { SymbolName } from "./symbols";
import "../../styles/swift-local.css";

/** VitalsScores fields the screen shows; null or missing means "not measured". */
export type ConditionScores = {
  readiness?: number | null;
  stress?: number | null;
  sleep?: number | null;
  /** A live focus-depth measurement from minutes ago takes over the hero ring. */
  liveFocus?: number | null;
  drivers?: string[];
};

export type ConditionSleep = {
  asleepMinutes: number;
  bedtime?: string | null;
  wakeTime?: string | null;
  deepMinutes: number;
  remMinutes: number;
  coreMinutes: number;
  awakenings: number;
};

export type ConditionMeal = {
  at: string;
  label: string;
  calories: number;
  proteinGrams?: number | null;
  carbsGrams?: number | null;
  fatGrams?: number | null;
  writtenToHealth: boolean;
};

export type ConditionDeepMeasure = {
  startedAt: string;
  seconds: number;
  focusDepth: number;
  meanHR: number;
  minHR: number;
  maxHR: number;
  hrvSDNN?: number | null;
  hasBeatIntervalSD?: boolean;
};

export type ConditionToday = {
  scores: ConditionScores;
  sleep?: ConditionSleep | null;
  meals?: ConditionMeal[];
  loggedCalories?: number;
  /** metrics.totalEnergyKcal — Apple Health's own burned total. */
  burnedCalories?: number | null;
  /** metrics.dietaryEnergyKcal — Apple Health's own food total. */
  healthCalories?: number | null;
  deepMeasures?: ConditionDeepMeasure[];
};

/** The weekly focus ledger (RecoveredTimeCard). An all-zero ledger renders nothing. */
export type ConditionLedger = {
  zoneMinutes: number;
  absorbed: number;
  escalated: number;
  loopsClosed: number;
  absorbRate?: number | null;
  bestDay?: { day: string; minutes: number } | null;
  delta?: { improving: boolean; percent?: number | null; minutes?: number | null } | null;
};

export type ConditionCoach = {
  headline: string;
  sleepAdvice: string[];
  focusAdvice: string[];
  oneThing: string;
  generatedAt: string;
};

export type ConditionPhoneLink = { relayedAt?: string | null; phoneSeen?: boolean };

/**
 * Optional typed view data for synthetic previews. Condition data comes from
 * Apple Health through the iPhone relay in Swift; the desktop build has no
 * such pipeline, so production renders without this prop: the full Swift
 * anatomy with em dashes, the source's own absent-state copy, one explicit
 * unavailable status, and no invented scores.
 */
export type ConditionViewData = {
  statusMessage?: string | null;
  /** The vitals switch; false renders the source's own "off" notice. */
  enabled?: boolean;
  lastRefreshAt?: string | null;
  phoneLink?: ConditionPhoneLink | null;
  focusWindows?: FocusWindowData[];
  ledger?: ConditionLedger | null;
  coach?: ConditionCoach | null;
  today?: ConditionToday | null;
};

const TESTFLIGHT_URL = "https://testflight.apple.com/join/U78MNCxj";

export function Condition({ data, openLink }: { data?: ConditionViewData | null; openLink?: (url: string) => void | Promise<void> }) {
  const { lang, t } = useLanguage();
  const [linkFailed, setLinkFailed] = useState(false);
  const openExternal = openLink ? (url: string) => {
    setLinkFailed(false);
    void Promise.resolve().then(() => openLink(url)).catch(() => setLinkFailed(true));
  } : undefined;
  const [measureSeconds, setMeasureSeconds] = useState(180);
  const now = new Date();
  const unavailable = !data;
  const today = data?.today ?? null;
  const scores = today?.scores ?? {};
  const windows = data?.focusWindows ?? [];
  const ringScore = scores.liveFocus ?? scores.readiness ?? null;
  const ringIsLive = scores.liveFocus != null;
  const ringTitle = ringIsLive ? focusDepthLabel(t, scores.liveFocus) : readinessLabel(t, scores.readiness);
  const drivers = scores.drivers ?? [];
  const sleep = today?.sleep && today.sleep.asleepMinutes > 0 ? today.sleep : null;
  const meals = today?.meals ?? [];
  const calories = Math.trunc(today?.healthCalories && today.healthCalories > 0 ? today.healthCalories : today?.loggedCalories ?? 0);
  const burned = today?.burnedCalories != null && today.burnedCalories > 0 ? Math.trunc(today.burnedCalories) : null;
  const latestMeasure = [...(today?.deepMeasures ?? [])].sort((a, b) => a.startedAt.localeCompare(b.startedAt)).at(-1) ?? null;
  const next = nextFocusWindow(windows, now);
  const observed = windows.reduce((sum, window) => sum + window.minutesObserved, 0);
  const bucket = dominantBucket(windows);
  const ledger = hasLedgerContent(data?.ledger) ? data?.ledger ?? null : null;
  const coach = data?.coach ?? null;
  const phone = data?.phoneLink ?? null;
  const relayed = phone?.relayedAt ?? null;
  const phoneSeen = phone?.phoneSeen ?? false;
  const statusMessage = data?.statusMessage ?? (unavailable ? t("localUi.conditionUnavailableStatus") : null);

  return (
    <div className="local-ui-screen local-ui-condition">
      {linkFailed && <p className="local-ui-message" role="alert">{t("linkError")}</p>}
      <div className="local-ui-condition-column">
        {data && data.enabled === false && (
          <p className="local-ui-notice local-ui-notice-off"><LocalSymbol name="pause.circle" size={16} />{t("localUi.conditionDisabledNotice")}</p>
        )}
        <PhoneLinkCard relayed={relayed} phoneSeen={phoneSeen} lang={lang} t={t} openLink={openExternal} />
        <section className="local-ui-hero">
          <FocusRing score={ringScore} isLive={ringIsLive}
            liveCaption={t("localUi.ringFocusDepth")} readyCaption={t("localUi.ringReadiness")} />
          <div className="local-ui-hero-main">
            <h3 className="local-ui-hero-label">{ringTitle}</h3>
            {drivers.length === 0
              ? <p className="local-ui-mute-text">{t("localUi.driversEmpty")}</p>
              : <ul className="local-ui-driver-list">
                  {drivers.map((driver) => <li key={driver}>{driver}</li>)}
                </ul>}
            {data?.lastRefreshAt && (
              <p className="local-ui-mute-text">{localized(t("localUi.updatedAgo"), { time: relativeAgo(data.lastRefreshAt, lang, now) })}</p>
            )}
          </div>
        </section>
        <div className="local-ui-stat-row">
          <StatTile icon="bolt.heart" title={t("localUi.tileReadiness")} score={scores.readiness}
            caption={readinessLabel(t, scores.readiness)} tint={craftedTint(scores.readiness)} />
          <StatTile icon="waveform.path.ecg" title={t("localUi.tileStress")} score={scores.stress}
            caption={stressLabel(t, scores.stress)} tint={craftedStressTint(scores.stress)} />
          <StatTile icon="moon.zzz" title={t("localUi.tileSleep")} score={scores.sleep}
            caption={sleepLabel(t, scores.sleep)} tint={craftedTint(scores.sleep)} />
        </div>
        {ledger && <LedgerCard ledger={ledger} t={t} />}
        <Card title={t("localUi.measureTitle")} icon="target">
          <p className="local-ui-dim-text">{localized(t("localUi.measureBody"), {
            duration: measureSeconds === 60 ? t("localUi.measureDuration1") : localized(t("localUi.measureDurationN"), { minutes: String(measureSeconds / 60) }),
          })}</p>
          <div className="local-ui-segmented" role="group" aria-label={t("localUi.measureLengthLabel")}>
            {[60, 180, 300].map((seconds) => (
              <button key={seconds} type="button" aria-pressed={measureSeconds === seconds}
                onClick={() => setMeasureSeconds(seconds)}>
                {seconds === 60 ? t("localUi.measure1Min") : seconds === 180 ? t("localUi.measure3Min") : t("localUi.measure5Min")}
              </button>
            ))}
          </div>
          <p className="local-ui-mute-text">{t("localUi.measureWatchHint")}</p>
          {latestMeasure && (
            <>
              <div className="local-ui-divider" />
              <div className="local-ui-measure-result">
                <div>
                  <span className="local-ui-measure-depth" style={{ color: craftedTint(latestMeasure.focusDepth) }}>
                    {latestMeasure.focusDepth}
                  </span>
                  <span className="local-ui-measure-depth-label">{focusDepthLabel(t, latestMeasure.focusDepth)}</span>
                </div>
                <div>
                  <p className="local-ui-dim-text local-ui-semibold">{localized(t("localUi.measureSession"), {
                    time: mealTime(new Date(latestMeasure.startedAt), lang), minutes: String(latestMeasure.seconds / 60),
                  })}</p>
                  <p className="local-ui-mute-text">{localized(t("localUi.measureAvg"), {
                    avg: String(Math.trunc(latestMeasure.meanHR)), min: String(Math.trunc(latestMeasure.minHR)), max: String(Math.trunc(latestMeasure.maxHR)),
                  })}</p>
                  {latestMeasure.hrvSDNN != null
                    ? <p className="local-ui-mute-text">{localized(t("localUi.hrvValue"), { value: String(Math.trunc(latestMeasure.hrvSDNN)) })}</p>
                    : latestMeasure.hasBeatIntervalSD && <p className="local-ui-mute-text">{t("localUi.hrvEstimated")}</p>}
                </div>
              </div>
            </>
          )}
        </Card>
        <Card title={t("localUi.goldenTitle")} icon="clock.badge.checkmark">
          <p className="local-ui-dim-text local-ui-semibold">{focusNarrative(t, windows)}</p>
          {bucket && (
            <p className="local-ui-dim-text local-ui-semibold local-ui-bucket"><LocalSymbol name="person.fill.checkmark" size={14} />{bucketLabel(t, bucket)}</p>
          )}
          {windows.length === 0
            ? <p className="local-ui-mute-text">{t("localUi.goldenWindowsEmpty")}</p>
            : <>
                <FocusWindowChart windows={windows} highlightHour={next?.hour ?? null} />
                {next && (
                  <p className="local-ui-link-text"><LocalSymbol name="arrow.right.circle.fill" size={15} />
                    {localized(t("localUi.goldenNext"), { label: windowLabel(next.hour) })}</p>
                )}
                <p className="local-ui-mute-text">{localized(t("localUi.goldenBasis"), { duration: vitalsDuration(t, observed) })}</p>
              </>}
        </Card>
        <Card title={t("localUi.sleepTitle")} icon="bed.double">
          {sleep
            ? <div className="local-ui-sleep-body">
                <div className="local-ui-sleep-head">
                  <span className="local-ui-big-number">{vitalsDuration(t, sleep.asleepMinutes)}</span>
                  {sleep.bedtime && sleep.wakeTime && (
                    <span className="local-ui-mute-text">{localized(t("localUi.sleepWindow"), { from: mealTime(new Date(sleep.bedtime), lang), to: mealTime(new Date(sleep.wakeTime), lang) })}</span>
                  )}
                </div>
                {sleep.deepMinutes + sleep.remMinutes + sleep.coreMinutes > 0
                  ? <SleepStages sleep={sleep} lang={lang} t={t} />
                  : <p className="local-ui-mute-text">{t("localUi.sleepNoStages")}</p>}
              </div>
            : <p className="local-ui-mute-text">{t("localUi.sleepEmpty")}</p>}
        </Card>
        <Card title={t("localUi.mealsTitle")} icon="fork.knife">
          <div className="local-ui-sleep-head">
            <span className="local-ui-big-number">{calories}</span>
            <span className="local-ui-kcal">{t("localUi.kcalUnit")}</span>
            {burned != null && <span className="local-ui-mute-text">{localized(t("localUi.mealsBurned"), { cal: String(burned) })}</span>}
          </div>
          {meals.map((meal) => (
            <div key={meal.at + meal.label} className="local-ui-meal-row">
              <span className="local-ui-meal-time">{mealTime(new Date(meal.at), lang)}</span>
              <span className="local-ui-meal-main">
                <span className="local-ui-meal-label">{meal.label}</span>
                <span className="local-ui-mute-text">{macroLine(meal, t)}</span>
              </span>
              {!meal.writtenToHealth && (
                <span title={t("localUi.mealPendingHelp")} className="local-ui-meal-pending">
                  <LocalSymbol name="arrow.triangle.2.circlepath" size={13} />
                </span>
              )}
            </div>
          ))}
          <p className="local-ui-mute-text">{t("localUi.mealsHint")}</p>
        </Card>
        <Card title={t("localUi.coachTitle")} icon="sparkles">
          {coach
            ? <div className="local-ui-coach-body">
                <p className="local-ui-dim-text local-ui-semibold">{coach.headline}</p>
                <AdviceList title={t("localUi.coachSleepSection")} items={coach.sleepAdvice} />
                <AdviceList title={t("localUi.coachFocusSection")} items={coach.focusAdvice} />
                <div className="local-ui-one-thing">
                  <span className="local-ui-star"><LocalSymbol name="star" size={12} /></span>
                  <span>{coach.oneThing}</span>
                </div>
                <p className="local-ui-mute-text">{localized(t("localUi.coachGenerated"), { time: relativeAgo(coach.generatedAt, lang, now) })}</p>
              </div>
            : <p className="local-ui-dim-text">{t("localUi.coachEmpty")}</p>}
        </Card>
        {statusMessage && (
          <p className="local-ui-notice local-ui-notice-status"><LocalSymbol name="exclamationmark.triangle" size={16} />{statusMessage}</p>
        )}
        <p className="local-ui-footnote">{t("localUi.footnote")}</p>
      </div>
    </div>
  );
}

function windowLabel(hour: number): string {
  return `${String(hour).padStart(2, "0")}:00–${String((hour + 1) % 24).padStart(2, "0")}:00`;
}

function macroLine(meal: ConditionMeal, t: ReturnType<typeof useLanguage>["t"]): string {
  const parts = [`${Math.trunc(meal.calories)}kcal`];
  if (meal.proteinGrams != null) parts.push(localized(t("localUi.macroProtein"), { g: String(Math.trunc(meal.proteinGrams)) }));
  if (meal.carbsGrams != null) parts.push(localized(t("localUi.macroCarbs"), { g: String(Math.trunc(meal.carbsGrams)) }));
  if (meal.fatGrams != null) parts.push(localized(t("localUi.macroFat"), { g: String(Math.trunc(meal.fatGrams)) }));
  return parts.join(" · ");
}

/** FocusRing, 132×132 with a 12pt band; a missing score is a quiet track, not a zero. */
function FocusRing({ score, isLive, liveCaption, readyCaption }: {
  score: number | null;
  isLive: boolean;
  liveCaption: string;
  readyCaption: string;
}) {
  const radius = 60;
  const circumference = 2 * Math.PI * radius;
  const fraction = score === null ? 0 : Math.max(0.02, score / 100);
  return (
    <span className="local-ui-ring" data-live={isLive || undefined}>
      <svg viewBox="0 0 132 132" width={132} height={132} aria-hidden="true">
        <circle cx="66" cy="66" r={radius} className="local-ui-ring-track" strokeWidth={12} />
        {score === null
          ? <circle cx="66" cy="66" r={radius} className="local-ui-ring-absent" strokeWidth={12} />
          : <circle cx="66" cy="66" r={radius} className="local-ui-ring-value" strokeWidth={12}
              stroke={ringStroke(score)} strokeDasharray={`${circumference * fraction} ${circumference}`}
              transform="rotate(-90 66 66)" />}
      </svg>
      <span className="local-ui-ring-center">
        <span className="local-ui-ring-score">{score === null ? "—" : score}</span>
        <span className="local-ui-ring-caption">{isLive ? liveCaption : readyCaption}</span>
      </span>
    </span>
  );
}

function ringStroke(score: number): string {
  if (score >= 80) return "var(--link)";
  if (score >= 65) return "var(--speaker-2)";
  if (score >= 50) return "var(--speaker-6)";
  if (score >= 35) return "var(--o1)";
  return "var(--rec)";
}

function StatTile({ icon, title, score, caption, tint }: {
  icon: SymbolName; title: string; score: number | null | undefined; caption: string; tint: string;
}) {
  const { t } = useLanguage();
  return (
    <section className="local-ui-stat-tile">
      <div className="local-ui-stat-head"><LocalSymbol name={icon} size={14} /><h4>{title}</h4></div>
      <div className="local-ui-stat-score">
        <span className="local-ui-stat-number" style={{ color: score == null ? "var(--mute)" : tint }}>
          {score == null ? "—" : score}
        </span>
        {score != null && <span className="local-ui-stat-of">{t("localUi.tileOutOf100")}</span>}
      </div>
      <p className="local-ui-stat-caption">{caption}</p>
    </section>
  );
}

function LedgerCard({ ledger, t }: {
  ledger: NonNullable<ConditionViewData["ledger"]>;
  t: ReturnType<typeof useLanguage>["t"];
}) {
  return (
    <Card title={t("localUi.ledgerTitle")} icon="shield.lefthalf.filled">
      <div className="local-ui-sleep-head">
        <span className="local-ui-zone-number">{vitalsDuration(t, ledger.zoneMinutes)}</span>
        <span className="local-ui-mute-text">{t("localUi.ledgerZoneSuffix")}</span>
        {ledger.delta && (
          <span className="local-ui-delta" data-up={ledger.delta.improving || undefined}
            title={t("localUi.deltaHelp")}>
            <LocalSymbol name={ledger.delta.improving ? "arrow.up.right" : "arrow.down.right"} size={11} />
            {ledger.delta.percent != null ? `${Math.abs(ledger.delta.percent)}%` : vitalsDuration(t, Math.abs(ledger.delta.minutes ?? 0))}
          </span>
        )}
      </div>
      <div className="local-ui-ledger-stats">
        <LedgerStat value={String(ledger.absorbed)} title={t("localUi.ledgerHandled")} tint="var(--link)" />
        <LedgerStat value={String(ledger.escalated)} title={t("localUi.ledgerNeeded")}
          tint={ledger.escalated > 0 ? "var(--o1)" : "var(--dim)"} />
        {ledger.loopsClosed > 0 && <LedgerStat value={String(ledger.loopsClosed)} title={t("localUi.ledgerWrapped")} tint="var(--dim)" />}
      </div>
      {ledger.absorbRate != null && (
        <p className="local-ui-dim-text">{localized(t("localUi.ledgerRate"), { percent: String(Math.trunc(ledger.absorbRate * 100)) })}</p>
      )}
      {ledger.bestDay && (
        <p className="local-ui-mute-text">{localized(t("localUi.ledgerBestDay"), {
          day: ledger.bestDay.day, duration: vitalsDuration(t, ledger.bestDay.minutes),
        })}</p>
      )}
    </Card>
  );
}

function LedgerStat({ value, title, tint }: { value: string; title: string; tint: string }) {
  return (
    <span className="local-ui-ledger-stat">
      <span className="local-ui-ledger-value" style={{ color: tint }}>{value}</span>
      <span className="local-ui-ledger-title">{title}</span>
    </span>
  );
}

function Card({ title, icon, children }: { title: string; icon: SymbolName; children: ReactNode }) {
  return (
    <section className="local-ui-condition-card">
      <div className="local-ui-condition-card-title"><LocalSymbol name={icon} size={16} /><h3>{title}</h3></div>
      {children}
    </section>
  );
}

function AdviceList({ title, items }: { title: string; items: string[] }) {
  if (items.length === 0) return null;
  return (
    <div className="local-ui-advice-list">
      <span className="local-ui-field-label">{title}</span>
      {items.map((item) => <span key={item} className="local-ui-advice-item">{item}</span>)}
    </div>
  );
}

function SleepStages({ sleep, lang, t }: {
  sleep: NonNullable<ConditionToday["sleep"]>;
  lang: ReturnType<typeof useLanguage>["lang"];
  t: ReturnType<typeof useLanguage>["t"];
}) {
  const segments = [
    { label: t("localUi.stageDeep"), minutes: sleep.deepMinutes, className: "local-ui-stage-deep" },
    { label: "REM", minutes: sleep.remMinutes, className: "local-ui-stage-rem" },
    { label: t("localUi.stageCore"), minutes: sleep.coreMinutes, className: "local-ui-stage-core" },
  ].filter((segment) => segment.minutes > 0);
  const total = Math.max(segments.reduce((sum, segment) => sum + segment.minutes, 0), 1);
  return (
    <>
      <div className="local-ui-stage-bars">
        {segments.map((segment) => (
          <span key={segment.label} className={`local-ui-stage-bar ${segment.className}`}
            style={{ flexGrow: segment.minutes / total }}
            aria-label={`${segment.label} ${segment.minutes}${lang === "ko" ? "분" : " min"}`} />
        ))}
      </div>
      <div className="local-ui-stage-legend">
        <span className="local-ui-stage-legend-item"><span className="local-ui-field-label">{t("localUi.stageDeep")}</span><span>{vitalsDuration(t, sleep.deepMinutes)}</span></span>
        <span className="local-ui-stage-legend-item"><span className="local-ui-field-label">{t("localUi.stageRem")}</span><span>{vitalsDuration(t, sleep.remMinutes)}</span></span>
        <span className="local-ui-stage-legend-item"><span className="local-ui-field-label">{t("localUi.stageCore")}</span><span>{vitalsDuration(t, sleep.coreMinutes)}</span></span>
        {sleep.awakenings > 0 && (
          <span className="local-ui-stage-legend-item">
            <span className="local-ui-field-label">{t("localUi.stageAwakenings")}</span>
            <span>{localized(t("localUi.stageAwakeningsCount"), { count: String(sleep.awakenings) })}</span>
          </span>
        )}
      </div>
    </>
  );
}

/** The Mac cannot read Apple Health; this card says where the link stands. */
function PhoneLinkCard({ relayed, phoneSeen, lang, t, openLink }: {
  relayed: string | null;
  phoneSeen: boolean;
  lang: ReturnType<typeof useLanguage>["lang"];
  t: ReturnType<typeof useLanguage>["t"];
  openLink?: (url: string) => void | Promise<void>;
}) {
  const steps = [
    { text: t("localUi.stepInstall"), done: phoneSeen, link: TESTFLIGHT_URL },
    { text: t("localUi.stepAllow"), done: false, link: null },
    { text: t("localUi.stepAccount"), done: false, link: null },
  ];
  return (
    <section className="local-ui-phone-card" data-relayed={relayed ? "true" : undefined}>
      <div className="local-ui-phone-head">
        <LocalSymbol name={relayed ? "heart.text.square.fill" : "iphone.and.arrow.forward"} size={17} />
        <div>
          <h3 className="local-ui-phone-title">{relayed ? t("localUi.phoneTitleConnected") : t("localUi.phoneTitleLink")}</h3>
          {relayed
            ? <p className="local-ui-mute-text">{localized(t("localUi.phoneLastMeasured"), { time: relativeAgo(relayed, lang) })}</p>
            : <p className="local-ui-mute-text">{phoneSeen ? t("localUi.phoneSeenNoData") : t("localUi.phoneSignIn")}</p>}
        </div>
      </div>
      {!relayed && (
        <>
          <div className="local-ui-phone-steps">
            {steps.map((step, index) => {
              const link = step.link;
              return (
                <div key={step.text} className="local-ui-phone-step">
                  <StepDot n={index + 1} done={step.done} />
                  <span>{step.text}</span>
                  {link && (openLink
                    ? <button type="button" className="local-ui-link-button" onClick={() => openLink(link)}>{t("localUi.stepOpen")}</button>
                    : <button type="button" className="local-ui-link-button" disabled title={t("localUi.gapOpenLink")}
                        aria-description={t("localUi.gapOpenLink")}>{t("localUi.stepOpen")}</button>)}
                </div>
              );
            })}
          </div>
          <p className="local-ui-mute-text">{t("localUi.phoneSyncNote")}</p>
        </>
      )}
    </section>
  );
}

/** The 24-hour focus profile: empty hours stay empty track, never zero bars. */
function FocusWindowChart({ windows, highlightHour }: { windows: FocusWindowData[]; highlightHour: number | null }) {
  const { t } = useLanguage();
  const byHour = new Map(windows.map((window) => [window.hour, window]));
  return (
    <div className="local-ui-window-chart">
      <div className="local-ui-window-bars">
        {Array.from({ length: 24 }, (_, hour) => {
          const window = byHour.get(hour);
          const highlighted = highlightHour === hour;
          return (
            <span key={hour} className="local-ui-window-bar" data-highlighted={highlighted || undefined}
              style={window
                ? { height: `${Math.max(3, 74 * window.score)}px`, background: barTint(window.score, highlighted) }
                : { height: "3px" }}
              aria-label={window
                ? localized(t("localUi.hourRecorded"), { label: windowLabel(hour), percent: String(Math.trunc(window.score * 100)) })
                : localized(t("localUi.hourEmpty"), { hour: String(hour) })} />
          );
        })}
      </div>
      <div className="local-ui-window-axis">
        {[0, 6, 12, 18].map((hour) => (
          <span key={hour}>{hour === 0 ? t("localUi.hourAxis0") : localized(t("localUi.hourAxisN"), { hour: String(hour) })}</span>
        ))}
      </div>
    </div>
  );
}

function barTint(score: number, highlighted: boolean): string {
  const base = craftedTint(Math.trunc(score * 100));
  return `color-mix(in srgb, ${base} ${highlighted ? 100 : 72}%, transparent)`;
}
