import { useState } from "react";
import { WorldFloor } from "../components/WorldFloor";
import type { DesktopData } from "../data/contract";
import { useWorldAgents } from "../data/useWorldAgents";
import { useThreadMap } from "../data/captain";
import { useLanguage } from "../strings/language";
import "../styles/world.css";

// World: the office my Arca runs, seen from above, as the whole screen. A room per project with the
// agents working in it (from the daemon's threads and sub-agents); click one to talk to it.
export function World({ data, onOpen }: {
  data: DesktopData;
  /** Opens an agent's thread. */
  onOpen?: (threadId: string) => void;
}) {
  const { t } = useLanguage();
  const [paused, setPaused] = useState(false);
  const departments = useWorldAgents(data, paused);
  const threadMap = useThreadMap(data, !paused);
  const rows = Array.isArray(departments) ? departments.filter((department) => department.agents.length > 0) : [];
  return <div className="world">
    <WorldFloor departments={rows} data={data} onOpen={onOpen} overlaps={threadMap?.overlaps} onPaused={setPaused} label={t("world")}
      hint={departments !== undefined && rows.length === 0 ? t("worldEmptyHint") : undefined} />
  </div>;
}
