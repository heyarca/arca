import { useEffect, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import type { DesktopData, SkillEntry } from "../data/contract";
import { useLocalToday, localDateOffset, type MeetingRow } from "../data/localMeetings";
import type { useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/insights.css";
import "../styles/connect.css";
import "../styles/world.css";

// World: your streak, the skills market, and what other people do with Arca. The streak counts days
// with a chat or a recording on this Mac; the market is the built-in skill catalog (every skill
// ships with Arca, nothing is for sale yet, so there is no buy button); community use cases need
// sharing between Arcas, which does not exist yet, so that section says so and offers nothing.
const REQUIREMENT_KEYS: Record<SkillEntry["requirement"]["kind"], StringKey> = {
  none: "worldNeedsNothing", anthropic: "worldNeedsAi", openAi: "worldNeedsAi",
  connector: "worldNeedsConnector", screenRecording: "worldNeedsScreen",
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

export function World({ data, chat, onTry }: {
  data: DesktopData; chat: ReturnType<typeof useChat>; onTry: (prompt: string) => void;
}) {
  const { lang, t } = useLanguage();
  const [skills, setSkills] = useState<SkillEntry[] | null>(null);
  const today = useLocalToday();
  const [meetings, setMeetings] = useState<MeetingRow[] | null>(null);
  const [messageDays, setMessageDays] = useState<string[] | null>(null);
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
      () => { if (current) setMessageDays(null); },
    );
    if (data.localMeetings) void Promise.resolve().then(() => data.localMeetings!.list()).then(
      (index) => { if (current) setMeetings(index.meetings); }, () => { if (current) setMeetings(null); },
    );
    return () => { current = false; };
  }, [data, today]);
  const chatDays = data.chatActivityDays ? messageDays : Array.isArray(chat.threads)
    ? chat.threads.flatMap(thread => thread.messages.map(message => day(message.createdAt))) : null;
  const ready = chatDays !== null && (!data.localMeetings || meetings !== null);
  const active = new Set([...(chatDays ?? []), ...(meetings ?? []).map(row => day(row.createdAt))]);
  const days = streak(active, today);
  const first = day(localDateOffset(today, -29).getTime());
  const last = day(today.getTime());
  const month = [...active].filter(value => value >= first && value <= last).length;
  const number = (value: number) => new Intl.NumberFormat(lang).format(value);
  return (
    <div className="insights world">
      <header className="insights-header"><h1>{t("world")}</h1></header>
      {ready && <section className="world-streak" aria-label={t("worldStreak")}>
        <span className="world-streak-pet"><ArcaPet size="card" mood={days > 0 ? "listening" : "idle"} /></span>
        <div>
          <p className="world-streak-value">{t("worldStreakDays").replace("{count}", number(days))}</p>
          <p className="connect-note">{month > 0 ? t("worldStreakDetail").replace("{count}", number(month)) : t("worldStreakStart")}</p>
        </div>
      </section>}
      <section className="world-section" aria-label={t("worldSkills")}>
        <h2>{t("worldSkills")}</h2>
        <p className="connect-note">{t("worldSkillsDetail")}</p>
        {skills === null ? <p className="quest-note" role="status">{t("loading")}</p>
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
      <section className="world-section" aria-label={t("worldCommunity")}>
        <h2>{t("worldCommunity")}</h2>
        <div className="world-community"><Icon name="globe" /><p>{t("worldCommunityEmpty")}</p></div>
      </section>
    </div>
  );
}
