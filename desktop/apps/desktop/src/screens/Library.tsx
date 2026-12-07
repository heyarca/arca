import { LocalLibrary } from "./LocalMeetings";
import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { LibrarySplit } from "../components/LibrarySplit";
import { Icon } from "../components/Icon";
import { StatusPanel } from "../components/StatusPanel";
import type { DesktopData, MeetingList, MeetingRead, MeetingSummary } from "../data/contract";
import type { RecordingPhase, RecordingStatus } from "../data/recording";
import type { useRelay } from "../data/useRelay";
import { locale } from "../strings/catalog";
import type { Language, StringKey, Translate } from "../strings/catalog";
import { duration, relativeDay, transcriptTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import { MeetingDetail, meetingSource } from "./MeetingDetail";
import { MemoryWiki, RecentRecordings } from "./MemoryWiki";
import { useRelayNotice } from "./RelayNotice";
import "../styles/swift-library.css";

// CompanionLibraryView keeps the 300-point list column and the reading stage
// visible in every relay state; the stage retires a selection only when the
// repository no longer returns it. Selection and detail live inside a scope
// keyed by [relay generation, login, repository], so an account or repository
// change retires them synchronously — the previous scope's UID is never
// re-read under the replacement scope.
const livePhases = new Set<RecordingPhase>(["starting", "recording", "paused", "stopping", "recovering"]);

const stageBadges: Record<RecordingPhase, StringKey> = {
  idle: "recordBadgeIdle",
  starting: "recordBadgeStarting",
  recording: "recordBadgeRecording",
  paused: "recordBadgePaused",
  stopping: "recordBadgeStopping",
  finished: "recordBadgeFinished",
  failed: "recordBadgeFailed",
  recovering: "recordBadgeRecovering",
};

function glyph(children: ReactNode) {
  return (
    <svg aria-hidden="true" className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">{children}</svg>
  );
}

function VideoGlyph() {
  return glyph(<><rect x="2.5" y="6.5" width="13" height="11" rx="3" /><path d="m15.5 10.5 6-3v9l-6-3" /></>);
}
function MicGlyph() {
  return glyph(<><rect x="9" y="2.5" width="6" height="12" rx="3" /><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3.5" /></>);
}
function DayGlyph() {
  return glyph(<><path d="M4 16.5a8 8 0 0 1 16 0" /><path d="M2.5 16.5h19M6 20h12" /></>);
}
function DocGlyph() {
  return glyph(<path d="M5 3h10l4 4v14H5zm3 7h8m-8 4h8m-8 4h5" />);
}
function SearchGlyph() {
  return glyph(<><circle cx="11" cy="11" r="6.5" /><path d="m20.2 20.2-4.6-4.6" /></>);
}
function CloseGlyph() {
  return glyph(<path d="m6 6 12 12m0-12L6 18" />);
}

function SourceGlyph({ source, seconds }: { source: string; seconds: number | null }) {
  if (seconds !== null && seconds <= 0) return <DocGlyph />;
  if (source === "macMeeting") return <VideoGlyph />;
  if (source === "voiceMemo") return <MicGlyph />;
  if (source === "dayLog") return <DayGlyph />;
  return <DocGlyph />;
}

export function Library({ data, relay, openProfile, onRecord, recording, recordingRequest, focus = null, startSearching = false, startWiki = false, promiseId, onOpenChat, newNote = 0, onNewNoteTaken }: {
  data: DesktopData; relay: ReturnType<typeof useRelay> | null; openProfile: () => void;
  onRecord?: () => void; recording?: RecordingStatus; recordingRequest?: number;
  /** Open on the Wiki side of the Recordings | Wiki toggle (the nav's Memory, a promise link). */
  startWiki?: boolean; promiseId?: string; onOpenChat?: (threadId: string) => void;
  /** A local recording to open first (Memory's recent recordings). */
  focus?: string | null;
  /** Open with the search field ready (Memory's "See all"). */
  startSearching?: boolean;
  /** ⌘I: open the Wiki side on a new blank note. */
  newNote?: number; onNewNoteTaken?: () => void;
}) {
  const { t } = useLanguage();
  // Recordings and Wiki are one place: the toggle swaps the list column in place, never the page.
  const [wiki, setWiki] = useState(startWiki);
  const [opened, setOpened] = useState(focus);
  const [searching, setSearching] = useState(startSearching);
  const [query, setQuery] = useState("");
  // The shell's Record button bumps the counter; the stage then replaces the
  // reading side until a recording is picked or the capture goes idle again.
  const [recordStage, setRecordStage] = useState(false);
  const lastRequest = useRef(recordingRequest);
  const wentLive = useRef(false);
  const relayState = relay?.state;
  const connected = relayState?.status === "attached" ? relayState.connection : null;
  const unattached = useRelayNotice(relay?.issue ?? (relay?.stale ? { kind: "stale" } : null),
    relay && !relay.configured ? "relayNotConfigured" : "noRepo");
  const loading = relay?.configured && !relayState && (relay.busy || (!relay.stale && relay.issue === null));
  useEffect(() => {
    if (recordingRequest !== undefined && recordingRequest !== lastRequest.current) {
      lastRequest.current = recordingRequest;
      setRecordStage(true);
    }
  }, [recordingRequest]);
  useEffect(() => {
    if (recording && livePhases.has(recording.phase)) wentLive.current = true;
    if (wentLive.current && (!recording || recording.phase === "idle")) {
      wentLive.current = false;
      setRecordStage(false);
    }
  }, [recording]);
  useEffect(() => { if (newNote) setWiki(true); }, [newNote]);
  const stage = recordStage;
  const live = recording ? livePhases.has(recording.phase) : false;
  function closeSearch() {
    setSearching(false);
    setQuery("");
  }
  const chrome = (
    <>
      <header className="swiftLib-listHeader">
        {searching ? (
          <input className="swiftLib-searchField" type="search" autoFocus value={query}
            placeholder={t("libraryUiSearchLibrary")}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Escape") closeSearch(); }} />
        ) : <h1 className="swiftLib-listTitle">{t("library")}</h1>}
        {!wiki && <button type="button" className="swiftLib-glass swiftLib-round"
          aria-label={t(searching ? "libraryUiCloseSearch" : "libraryUiSearch")}
          onClick={searching ? closeSearch : () => setSearching(true)}>
          {searching ? <CloseGlyph /> : <SearchGlyph />}
        </button>}
      </header>
      <div className="swiftLib-segments swiftLib-glass">
        <button type="button" className="swiftLib-segment" aria-current={!wiki || undefined} onClick={() => setWiki(false)}>{t("recordings")}</button>
        <button type="button" className="swiftLib-segment" aria-current={wiki || undefined} onClick={() => { closeSearch(); setWiki(true); }}>{t("libraryUiWiki")}</button>
      </div>
    </>
  );
  function openRecording(id: string | null) {
    setOpened(id);
    setQuery("");
    setSearching(id === null);
    setWiki(false);
  }
  let panes: ReactNode;
  if (wiki) {
    panes = <MemoryWiki data={data} chrome={chrome} initialPromiseId={promiseId} onOpenChat={onOpenChat} newNote={newNote}
      onNewNoteTaken={onNewNoteTaken} onOpenLibrary={openRecording} />;
  } else if (data.localMeetings) {
    panes = <LocalLibrary key={opened ?? ""} data={data} api={data.localMeetings} chrome={chrome} query={query} initial={opened}
      liveStage={live && recording ? <RecordingStage status={recording} /> : null} />;
  } else if (relay && connected) {
    panes = <div className="swiftLib">
      <ScopedLibrary key={JSON.stringify([relay.generation, connected.account.login, connected.repository.fullName])}
        data={data} relay={relay} query={query} onRecord={onRecord} recording={recording} stage={stage} live={live}
        onExitStage={() => setRecordStage(false)} chrome={chrome} />
    </div>;
  } else {
    panes = <div className="swiftLib">
      <aside className="swiftLib-list">
        {chrome}
        {loading ? <p className="loading" role="status">{t("loading")}</p> : (
          <div className="swiftLib-status">
            <StatusPanel title={unattached} icon="library">
              <button type="button" className="button primary" onClick={openProfile}>{t("setUpSync")}</button>
            </StatusPanel>
          </div>
        )}
      </aside>
      <section className="swiftLib-detail">
        {recording && (stage || live) ? <RecordingStage status={recording} /> : <EmptyStage />}
      </section>
    </div>;
  }
  const split = <LibrarySplit>{panes}</LibrarySplit>;
  if (!wiki || !data.localMeetings) return split;
  return <div className="memory">
    <header className="memory-top"><RecentRecordings data={data} real onOpenLibrary={openRecording} /></header>
    {split}
  </div>;
}

function ScopedLibrary({ data, relay, query, onRecord, recording, stage, live, onExitStage, chrome }: {
  data: DesktopData; relay: ReturnType<typeof useRelay>; query: string;
  onRecord?: () => void; recording?: RecordingStatus; stage: boolean; live: boolean;
  onExitStage: () => void; chrome: ReactNode;
}) {
  const [selected, setSelected] = useState<string | null>(null);
  return (
    <>
      <aside className="swiftLib-list">
        {chrome}
        <LibraryList data={data} relay={relay} query={query} onRecord={onRecord}
          recording={recording} selected={selected}
          onSelect={(uid) => { onExitStage(); setSelected(uid); }} />
      </aside>
      <section className="swiftLib-detail">
        {recording && (stage || (live && selected === null)) ? <RecordingStage status={recording} />
          : selected !== null ? (
            <SelectedMeeting key={selected} uid={selected} data={data} relay={relay} onBack={() => setSelected(null)} />
          ) : <EmptyStage />}
      </section>
    </>
  );
}

type MeetingDay = { key: string; label: string; today: boolean; meetings: MeetingSummary[] };

// Newest day first; the relay list already arrives newest-first, and each day
// keeps that order like SessionListView.macGroups.
function dayGroups(meetings: MeetingSummary[], lang: Language, t: Translate): MeetingDay[] {
  const ordered = [...meetings].sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  const dayTitle = new Intl.DateTimeFormat(locale[lang], { month: "long", day: "numeric", weekday: "long" });
  const groups: MeetingDay[] = [];
  for (const item of ordered) {
    const day = new Date(item.createdAt);
    const key = `${day.getFullYear()}-${day.getMonth() + 1}-${day.getDate()}`;
    const last = groups[groups.length - 1];
    if (last && last.key === key) {
      last.meetings.push(item);
      continue;
    }
    const relative = relativeDay(item.createdAt, new Date());
    groups.push({
      key,
      label: relative === null ? dayTitle.format(day) : t(relative),
      today: relative === "today",
      meetings: [item],
    });
  }
  return groups;
}

// Local search over exactly the fields the list contract returns.
function matchesQuery(meeting: MeetingSummary, query: string, t: Translate) {
  const needle = query.trim().toLowerCase();
  if (needle.length === 0) return true;
  const sources = [meeting.title, meeting.sourceRaw, meeting.meetingApp ?? "", t(meetingSource(meeting.sourceRaw))];
  return sources.some((value) => value.toLowerCase().includes(needle));
}

function LibraryList({ data, relay, query, selected, onSelect, onRecord, recording }: {
  data: DesktopData; relay: ReturnType<typeof useRelay>;
  query: string; selected: string | null; onSelect: (uid: string | null) => void;
  onRecord?: () => void; recording?: RecordingStatus;
}) {
  const { lang, t } = useLanguage();
  const [list, setList] = useState<MeetingList | null>(null);
  const [issue, setIssue] = useState<{ error: unknown } | null>(null);
  const [reload, setReload] = useState(0);
  const { accept, readFailure, generation } = relay;
  const notice = useRelayNotice(issue?.error, "loadError");
  // The shell owns the one recording subscription; the list only reflects it.
  const live = recording ? livePhases.has(recording.phase) : false;

  useEffect(() => {
    let current = true;
    void data.listMeetings().then((result) => {
      if (!current) return;
      if (accept(result.generation) && result.generation === generation) setList(result.value);
      else readFailure({ kind: "stale" });
    }, (error: unknown) => {
      if (current && !readFailure(error)) setIssue({ error });
    });
    return () => { current = false; };
  }, [data, accept, readFailure, generation, reload]);

  const known = list && (list.kind === "ready" || list.kind === "offline") ? list.meetings ?? [] : [];
  useEffect(() => {
    if (selected !== null && !known.some((item) => item.uid === selected)) onSelect(null);
  }, [known, onSelect, selected]);

  // SessionListView.onMoveCommand: arrows walk the filtered list and clamp.
  function moveSelection(direction: 1 | -1) {
    if (filtered.length === 0) return;
    const index = selected === null ? -1 : filtered.findIndex((item) => item.uid === selected);
    const next = direction === 1
      ? filtered[Math.min(index + 1, filtered.length - 1)]
      : filtered[Math.max(index - 1, 0)];
    if (next && next.uid !== selected) onSelect(next.uid);
  }

  function retry() {
    setIssue(null);
    setReload((attempt) => attempt + 1);
  }
  if (list === null) return issue === null ? <p className="loading" role="status">{t("loading")}</p> : (
    <div className="swiftLib-status">
      <StatusPanel title={notice} icon="library">
        <button type="button" className="button" onClick={retry}>{t("tryAgain")}</button>
      </StatusPanel>
    </div>
  );

  const meetings = list.kind === "empty" ? [] : list.meetings ?? [];
  const offline = list.kind === "offline";
  const filtered = meetings.filter((item) => matchesQuery(item, query, t));
  const groups = dayGroups(filtered, lang, t);
  if (live && groups[0]?.today !== true) {
    groups.unshift({ key: "live", label: t("today"), today: true, meetings: [] });
  }
  return (
    <>
      {issue !== null && <div className="offline-strip" role="alert">{notice}
        <button type="button" className="button" onClick={retry}>{t("tryAgain")}</button>
      </div>}
      {offline && (
        <div className="offline-strip" role="status">
          <Icon name="offline" /><strong>{t("offline")}</strong><span>{t(meetings.length ? "offlineCached" : "offlineNoCache")}</span>
        </div>
      )}
      {meetings.length === 0 && !live ? (!offline && (
        <div className="swiftLib-card">
          <p className="swiftLib-cardText">{t("libraryUiEmptyList")}</p>
          {onRecord && <button type="button" className="swiftLib-insetPill" onClick={onRecord}>{t("record")}</button>}
        </div>
      )) : (
        <div className="swiftLib-listScroll" tabIndex={0}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown") { event.preventDefault(); moveSelection(1); }
            if (event.key === "ArrowUp") { event.preventDefault(); moveSelection(-1); }
          }}>
          {filtered.length === 0 && !live && <p className="swiftLib-noMatch">{t("libraryUiNoMatch")}</p>}
          {groups.map((group) => (
            <section className="swiftLib-day" key={group.key}>
              <h3 className="swiftLib-dayHeading">
                <span>{group.label}</span>
                <span>{group.meetings.length + (group.today && live ? 1 : 0)}</span>
              </h3>
              <ul className="swiftLib-cards">
                {group.today && live && recording && <LiveRow key="live" status={recording} />}
                {group.meetings.map((meeting) => (
                  <MeetingRow key={meeting.uid} meeting={meeting}
                    active={selected === meeting.uid} select={() => onSelect(meeting.uid)} />
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </>
  );
}

function LiveRow({ status }: { status: RecordingStatus }) {
  const { lang, t } = useLanguage();
  return (
    <li>
      <div className="swiftLib-row swiftLib-live">
        <span className="swiftLib-rowMain">
          <span className="swiftLib-liveTitle"><span className="swiftLib-liveDot" />{t("libraryUiRecordingNow")}</span>
          <span className="swiftLib-rowMeta">
            <span>{status.phase === "paused" ? t("libraryUiPaused") : transcriptTime(status.elapsedMs / 1000, lang)}</span>
            <span>{t("libraryUiThisMac")}</span>
          </span>
        </span>
      </div>
    </li>
  );
}

function MeetingRow({ meeting, active, select }: { meeting: MeetingSummary; active: boolean; select: () => void }) {
  const { lang, t } = useLanguage();
  const time = new Intl.DateTimeFormat(locale[lang], { hour: "numeric", minute: "2-digit" })
    .format(new Date(meeting.createdAt));
  const parts = [
    time,
    meeting.duration !== null && meeting.duration > 0 ? duration(meeting.duration, lang) : null,
    meeting.meetingApp || t(meetingSource(meeting.sourceRaw)),
  ];
  return (
    <li>
      <button type="button" className="swiftLib-row" aria-current={active ? "true" : undefined} onClick={select}>
        <span className="swiftLib-tile"><SourceGlyph source={meeting.sourceRaw} seconds={meeting.duration} /></span>
        <span className="swiftLib-rowMain">
          <span className="swiftLib-rowTitle">{meeting.title}</span>
          <span className="swiftLib-rowMeta">
            <SourceGlyph source={meeting.sourceRaw} seconds={meeting.duration} />
            <span>{parts.filter((part): part is string => part !== null).join(" · ")}</span>
          </span>
          {meeting.stateRaw === "processing" && (
            <span className="swiftLib-processing"><span className="swiftLib-processingDot" />{t("libraryUiWritingItUp")}</span>
          )}
        </span>
      </button>
    </li>
  );
}

// ArcaEmptyState: mascot, title, one sentence — no action in the library.
function EmptyStage() {
  const { t } = useLanguage();
  return (
    <div className="swiftLib-empty">
      <ArcaPet size="empty" />
      <h2 className="swiftLib-emptyTitle">{t("libraryUiPickRecording")}</h2>
      <p className="swiftLib-emptyHint">{t("libraryUiShortcutHint")}</p>
    </div>
  );
}

// The recorder stage during a capture: the shared recording status only —
// the sidebar owns the controls and no local waveform or transcript exists.
function RecordingStage({ status }: { status: RecordingStatus }) {
  const { lang, t } = useLanguage();
  return (
    <div className="swiftLib-empty">
      <span className="swiftLib-liveDot" aria-hidden="true" />
      <h2 className="swiftLib-emptyTitle">{t(stageBadges[status.phase])}</h2>
      <p role="timer" aria-label={t("recordElapsed")} className="swiftLib-emptyHint">
        {transcriptTime(status.elapsedMs / 1000, lang)}
      </p>
    </div>
  );
}

function SelectedMeeting({ uid, data, relay, onBack }: {
  uid: string; data: DesktopData; relay: ReturnType<typeof useRelay>; onBack: () => void;
}) {
  const { t } = useLanguage();
  const [read, setRead] = useState<MeetingRead | null>(null);
  const [issue, setIssue] = useState<{ error: unknown } | null>(null);
  const [retry, setRetry] = useState(0);
  const { accept, readFailure, generation } = relay;
  const notice = useRelayNotice(issue?.error, "loadError");
  useEffect(() => {
    let current = true;
    void data.readMeeting(uid).then((result) => {
      if (!current) return;
      if (accept(result.generation) && result.generation === generation) setRead(result.value);
      else readFailure({ kind: "stale" });
    }, (error: unknown) => {
      if (current && !readFailure(error)) setIssue({ error });
    });
    return () => { current = false; };
  }, [data, uid, accept, readFailure, generation, retry]);
  const title = read?.kind === "ready" ? read.meeting.summary.title : "";
  return (
    <article className="swiftLib-note">
      <header className="swiftLib-noteHeader">
        <button type="button" className="swiftLib-glass swiftLib-round swiftLib-back" onClick={onBack}
          aria-label={t("back")}><Icon name="back" /></button>
        <span className="swiftLib-glass swiftLib-titlePill">{title}</span>
        <span className="swiftLib-noteWing" aria-hidden="true" />
      </header>
      {issue !== null ? <div className="swiftLib-status">
        <StatusPanel title={notice} icon="note">
          <button type="button" className="button" onClick={() => { setIssue(null); setRetry((attempt) => attempt + 1); }}>{t("tryAgain")}</button>
        </StatusPanel>
      </div> : read === null ? <p className="loading" role="status">{t("loading")}</p>
        : read.kind === "ready" ? (
          <div className="swiftLib-noteBody"><MeetingDetail meeting={read.meeting} data={data} /></div>
        ) : (
          <div className="swiftLib-status">
            <StatusPanel title={t(read.kind === "offline" ? "offline" : "loadError")} icon="note" />
          </div>
        )}
    </article>
  );
}
