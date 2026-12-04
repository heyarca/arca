import { useEffect, useMemo, useRef, useState } from "react";
import { AgentSkills } from "../components/AgentSkills";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { Sample } from "../components/Sample";
import { WorldScene } from "../components/WorldScene";
import type { DesktopData, PromiseCounts, SkillEntry } from "../data/contract";
import type { HarnessData, RunListItem } from "../data/harness";
import { useLocalToday, localDateOffset, type MeetingRow } from "../data/localMeetings";
import { progress, REPAIRS, type ProgressSource, type RepairId } from "../data/progress";
import { samples } from "../data/samples";
import { useSource } from "../data/useSource";
import type { useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/insights.css";
import "../styles/connect.css";
import "../styles/world.css";

// World: my Arca and the world it lives in, then Explore and the skills market.
// The Arca grows from real counts on this Mac (chats, active days, recordings, finished runs, kept
// promises); a source this host cannot read is left out, never shown as zero. Each level repairs a
// piece of the world. Explore needs sharing between Arcas, which does not exist yet, so it is a
// tagged sample. The market is the built-in skill catalog (all included, nothing to buy yet).
const REQUIREMENT_KEYS: Record<SkillEntry["requirement"]["kind"], StringKey> = {
  none: "worldNeedsNothing", anthropic: "worldNeedsAi", openAi: "worldNeedsAi",
  connector: "worldNeedsConnector", screenRecording: "worldNeedsScreen",
};
const SOURCE_KEYS: Record<ProgressSource, StringKey> = {
  chats: "worldSourceChats", days: "worldSourceDays", recordings: "worldSourceRecordings", runs: "worldSourceRuns", promises: "worldSourcePromises",
};
const REPAIR_KEYS: Record<RepairId, StringKey> = {
  shelter: "worldRepairShelter", grass: "worldRepairGrass", lights: "worldRepairLights",
  windmill: "worldRepairWindmill", garden: "worldRepairGarden", signal: "worldRepairSignal",
};

/** The local calendar day of a timestamp, as yyyy-mm-dd. */
function day(value: string | number) {
  const date = new Date(value);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
}

/** Consecutive active days ending today (or yesterday, so a streak survives until the day ends). */
export function streak(activeDays: Set<string>, today = new Date()) {
  const cursor = new Date(today);
  if (!activeDays.has(day(cursor.getTime()))) cursor.setDate(cursor.getDate() - 1);
  let count = 0;
  while (activeDays.has(day(cursor.getTime()))) { count++; cursor.setDate(cursor.getDate() - 1); }
  return count;
}

/** Counts up to a number over ~0.7 s; jumps straight there under reduced motion. */
function useCountUp(target: number) {
  const [shown, setShown] = useState(0);
  const last = useRef(0);
  useEffect(() => {
    const from = last.current;
    const still = typeof requestAnimationFrame !== "function" || (typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches);
    if (still || from === target) { last.current = target; setShown(target); return; }
    let frame = 0;
    const start = performance.now();
    const step = (now: number) => {
      const k = Math.min(1, (now - start) / 700);
      last.current = Math.round(from + (target - from) * (1 - (1 - k) ** 3));
      setShown(last.current);
      if (k < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [target]);
  return shown;
}

export function World({ data, chat, harness, seed = "local", onTry, focusAgentSkills, initialSkillProjectId }: {
  data: DesktopData; chat: ReturnType<typeof useChat>; harness?: HarnessData; seed?: string; onTry: (prompt: string) => void;
  focusAgentSkills?: boolean; initialSkillProjectId?: string;
}) {
  const { lang, t } = useLanguage();
  const [skills, setSkills] = useState<SkillEntry[] | null>(null);
  const today = useLocalToday();
  // null while loading; "error" when the source failed (left out, never shown as zero).
  const [meetings, setMeetings] = useState<MeetingRow[] | "error" | null>(null);
  const [messageDays, setMessageDays] = useState<string[] | "error" | null>(null);
  const promises = useSource<PromiseCounts>(data.promiseCounts, "promise counts");
  const readRuns = useMemo(() => harness ? () => harness.listRuns() : undefined, [harness]);
  const runs = useSource<RunListItem[]>(readRuns, "runs");
  useEffect(() => {
    let current = true;
    if (data.skillCatalog) void Promise.resolve().then(() => data.skillCatalog!()).then(
      (rows) => { if (current) setSkills(rows); },
      (error: unknown) => { console.warn("Arca world: the skill catalog could not be read", error); if (current) setSkills([]); },
    );
    else setSkills([]);
    return () => { current = false; };
  }, [data]);
  useEffect(() => {
    let current = true;
    if (data.chatActivityDays) void data.chatActivityDays().then(
      (days) => { if (current) setMessageDays(days); },
      () => { if (current) setMessageDays("error"); },
    );
    if (data.localMeetings) void Promise.resolve().then(() => data.localMeetings!.list()).then(
      (index) => { if (current) setMeetings(index.meetings); }, () => { if (current) setMeetings("error"); },
    );
    return () => { current = false; };
  }, [data, today]);
  const threads = Array.isArray(chat.threads) ? chat.threads : null;
  const chatDays = data.chatActivityDays ? messageDays : threads ? threads.flatMap(thread => thread.messages.map(message => day(message.createdAt)))
    : chat.threads === "error" ? "error" : null;
  const meetingRows = Array.isArray(meetings) ? meetings : null;
  // Every source has answered or failed; the ones that loaded count.
  const ready = chatDays !== null && (!data.localMeetings || meetings !== null);
  const daysKnown = Array.isArray(chatDays) && (!data.localMeetings || meetingRows !== null);
  const active = new Set([...(Array.isArray(chatDays) ? chatDays : []), ...(meetingRows ?? []).map(row => day(row.createdAt))]);
  const missing: StringKey[] = [
    ...(chat.threads === "error" ? ["worldSourceChats" as const] : []),
    ...(!daysKnown && ready ? ["worldSourceDays" as const] : []),
    ...(meetings === "error" ? ["worldSourceRecordings" as const] : []),
  ];
  const days = streak(active, today);
  const first = day(localDateOffset(today, -29).getTime());
  const last = day(today.getTime());
  const month = [...active].filter(value => value >= first && value <= last).length;
  const number = (value: number) => new Intl.NumberFormat(lang).format(value);
  const fill = (key: StringKey, values: Record<string, string | number>) =>
    t(key).replace(/\{(\w+)\}/g, (whole, name: string) => name in values ? String(values[name]) : whole);

  const grown = progress({
    chats: threads ? threads.length : null,
    days: daysKnown ? active.size : null,
    recordings: meetingRows ? meetingRows.filter((row) => row.phase === "complete").length : null,
    runs: runs ? runs.filter(({ run }) => run.state === "succeeded").length : null,
    promises: promises ? promises.done : null,
  });
  const level = useCountUp(grown.level);
  const xp = useCountUp(grown.xp);
  const nextRepair = REPAIRS.find((repair) => repair.level > grown.level);
  const example = samples(lang);
  return (
    <div className="insights world">
      <header className="insights-header"><h1>{t("world")}</h1></header>
      <section className="world-home" aria-label={t("worldMyArca")}>
        <WorldScene level={grown.level} seed={seed} label={fill("worldSceneLabel", { level: grown.level })} />
        {ready && <div className="world-level">
          <div className="world-level-main">
            <p className="world-level-head">
              <span className="world-level-name">{t("worldMyArca")}</span>
              <span className="world-level-value" aria-label={fill("worldLevel", { level: grown.level })}>{fill("worldLevel", { level: number(level) })}</span>
              <span className="world-level-xp">{fill("worldXp", { xp: number(xp) })}</span>
            </p>
            <span className="world-meter" role="progressbar" aria-label={fill("worldXpToNext", { xp: number(grown.toNext), level: grown.level + 1 })}
              aria-valuemin={0} aria-valuemax={grown.levelSpan} aria-valuenow={grown.intoLevel}>
              <span style={{ width: `${Math.round(grown.intoLevel / grown.levelSpan * 100)}%` }} /></span>
            <p className="world-level-next">{fill("worldXpToNext", { xp: number(grown.toNext), level: grown.level + 1 })}
              {t("actionsUi.separator")}{nextRepair ? fill("worldNextRepair", { repair: t(REPAIR_KEYS[nextRepair.id]) }) : t("worldAllRepaired")}</p>
          </div>
          <div className="world-streak" role="group" aria-label={t("worldStreak")}>
            <ArcaPet size="nav" mood={days > 0 ? "listening" : "idle"} />
            <div>
              <p className="world-streak-value">{t("worldStreakDays").replace("{count}", number(days))}</p>
              <p className="connect-note">{month > 0 ? t("worldStreakDetail").replace("{count}", number(month)) : t("worldStreakStart")}</p>
            </div>
          </div>
        </div>}
      </section>
      {ready && <div className="world-grid">
        {(grown.rows.length > 0 || missing.length > 0) && <section className="insights-panel" aria-label={t("worldEarned")}>
          <h2>{t("worldEarned")}</h2>
          <ul className="world-earned">{grown.rows.map((row) => <li key={row.source}>
            <span className="world-earned-name">{t(SOURCE_KEYS[row.source])}</span>
            <span className="world-earned-count">{number(row.count)}</span>
            <span className="world-earned-xp">{fill("worldSourceXp", { xp: number(row.xp) })}</span>
          </li>)}</ul>
          <p className="connect-note">{t("worldEarnedDetail")}</p>
          {missing.length > 0 && <p className="connect-note" role="status">{t("worldSourcesMissing").replace("{sources}", missing.map((key) => t(key)).join(", "))}</p>}
        </section>}
        <section className="insights-panel" aria-label={t("worldRepairs")}>
          <h2>{t("worldRepairs")}</h2>
          <ul className="world-repairs">{REPAIRS.map((repair) => {
            const locked = repair.level > grown.level;
            return <li key={repair.id} className="world-repair" data-locked={locked || undefined}>
              <span className="world-repair-name">{t(REPAIR_KEYS[repair.id])}</span>
              <span className="world-repair-state">{locked ? fill("worldRepairLocked", { level: repair.level }) : t("worldRepairDone")}</span>
            </li>;
          })}</ul>
        </section>
      </div>}
      <section className="world-section" aria-label={t("worldExplore")}>
        <h2>{t("worldExplore")}</h2>
        <p className="connect-note">{t("worldExploreDetail")}</p>
        <Sample hint={t("sampleArcasConnect")} label={t("worldExplore")}>
          <ul className="world-arcas">{example.arcas.map((arca) => <li key={arca.owner} className="world-arca">
            <ArcaPet size="card" colorId={arca.color} />
            <span className="world-arca-owner">{arca.owner}</span>
            <span className="world-arca-level">{fill("worldExploreLevel", { level: arca.level })}</span>
            <p>{arca.building}</p>
            <ul className="world-chips">{arca.skills.map((skill) => <li key={skill}>{skill}</li>)}</ul>
          </li>)}</ul>
        </Sample>
      </section>
      <section className="world-section" aria-label={t("worldSkills")}>
        <h2>{t("worldSkills")}</h2>
        <AgentSkills api={data.agentSkillLinks} projects={chat.projects} initialProjectId={initialSkillProjectId} focus={focusAgentSkills} />
        <p className="connect-note">{t("worldSkillsDetail")}</p>
        {skills === null ? <div className="workspace-skeleton" aria-hidden="true" />
          : skills.length === 0 ? <p className="quest-note">{t("worldSkillsEmpty")}</p>
            : <ul className="world-skills">{skills.map((skill) => {
              const prompt = lang === "ko" ? skill.tryPromptKo : skill.tryPromptEn;
              return <li key={skill.id} className="world-skill">
                <h3>{lang === "ko" ? skill.nameKo : skill.nameEn}</h3>
                <p>{lang === "ko" ? skill.blurbKo : skill.blurbEn}</p>
                <div className="world-skill-foot">
                  <span className="world-tag">{t(REQUIREMENT_KEYS[skill.requirement.kind])}</span>
                  {prompt && <button type="button" className="world-try" onClick={() => onTry(prompt)}><Icon name="bolt" /><span>{t("worldTry")}</span></button>}
                </div>
              </li>;
            })}</ul>}
      </section>
    </div>
  );
}
