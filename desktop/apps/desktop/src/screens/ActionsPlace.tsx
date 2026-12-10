import { useCallback, useEffect, useMemo, useState } from "react";
import { InsightsPane } from "../components/actions/InsightsPane";
import { RecapStory } from "../components/actions/RecapStory";
import { SplitPane } from "../components/actions/SplitPane";
import { TodoList } from "../components/actions/TodoList";
import { runStateKey } from "../components/runs/labels";
import type { RecapDoc } from "../data/actionsApi";
import type { DesktopData } from "../data/contract";
import type { HarnessData } from "../data/harness";
import { useLocalToday } from "../data/localMeetings";
import { buildTodos, completedTodos, type Todo } from "../data/todos";
import { useActionsData } from "../data/useActionsData";
import type { Recaps } from "../data/recaps";
import type { useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import type { MemoryViewData } from "./local/Memory";
import "../styles/actions-place.css";

/** Actions: what you owe on the left, what your week says on the right, and the recaps that tell it as a story. */
export function ActionsPlace({ data, memory, chat, harness, recaps, onOpenPromise, onOpenChat, onOpenRuns, onOpenMeeting, openRecap, onOpenedRecap }: {
  data: DesktopData; memory?: MemoryViewData | null; chat: ReturnType<typeof useChat>; harness?: Pick<HarnessData, "listRuns">;
  recaps: Recaps;
  onOpenPromise: (id: string) => void; onOpenChat: (id: string) => void; onOpenRuns: () => void;
  /** Opens a meeting's notes page (a to-do's source chip). */
  onOpenMeeting?: (meetingId: string) => void;
  /** A recap id the shell wants played right away (its notification was opened). */
  openRecap?: string | null; onOpenedRecap?: () => void;
}) {
  const { t } = useLanguage();
  useLocalToday();
  const now = new Date();
  const source = useActionsData(data, harness);
  const [playing, setPlaying] = useState<RecapDoc | null>(null);
  const { docs, markSeen } = recaps;
  const play = useCallback((doc: RecapDoc) => { setPlaying(doc); markSeen(doc.id); }, [markSeen]);
  useEffect(() => {
    if (!openRecap) return;
    const doc = docs.find((d) => d.id === openRecap);
    if (doc) { play(doc); onOpenedRecap?.(); }
  }, [openRecap, docs, play, onOpenedRecap]);

  const todos = useMemo(() => buildTodos({
    index: source.index ?? null, asks: source.asks ?? [], runs: source.runs ?? [], now, localSnooze: source.localSnooze,
    runTitle: ({ run, title }) => title?.trim() || t(runStateKey[run.state]), runNote: (state) => t(runStateKey[state]),
  }), [source.index, source.asks, source.runs, source.localSnooze, now.toDateString(), t]);
  const meetingIds = useMemo(() => source.meetings ? new Set(source.meetings.map((m) => m.id)) : null, [source.meetings]);
  const loaded = source.index !== undefined && source.asks !== undefined && source.runs !== undefined;
  const unavailable = loaded && source.index === null && source.asks === null && source.runs === null;

  const open = (todo: Todo) => {
    if (todo.kind === "promise") onOpenPromise(todo.id);
    else if (todo.kind === "ask" && todo.threadId) onOpenChat(todo.threadId);
    else if (todo.kind === "run") onOpenRuns();
  };
  const projects = chat.projects.map(({ id, title }) => ({ id, title }));

  const completed = useMemo(() => completedTodos(source.kept ?? []), [source.kept]);

  return (
    <div className="actions-place">
      <SplitPane
        first={<TodoList todos={todos} now={now} loaded={loaded} unavailable={unavailable} canAdd={source.canWrite} completed={completed}
          onComplete={source.complete} onSnooze={source.snooze} onDiscard={source.discard} onReopen={source.reopen} onAdd={source.add} onOpen={open}
          onOpenMeeting={onOpenMeeting} onOpenChat={onOpenChat} meetingIds={meetingIds} />}
        second={<InsightsPane data={data} sources={source} now={now} memory={memory} projects={projects}
          recaps={{ enabled: recaps.enabled, docs, seen: recaps.seen }} onPlay={play} />} />
      {playing && <RecapStory doc={playing} onClose={() => setPlaying(null)} />}
    </div>
  );
}
