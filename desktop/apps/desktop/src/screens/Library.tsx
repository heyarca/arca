import { useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { RecordControl } from "../components/RecordControl";
import { StatusPanel } from "../components/StatusPanel";
import type { DesktopData, MeetingList, MeetingRead, MeetingSummary } from "../data/contract";
import type { useRelay } from "../data/useRelay";
import { dateAndTime, duration } from "../strings/format";
import { useLanguage } from "../strings/language";
import { MeetingDetail, meetingSource } from "./MeetingDetail";
import { useRelayNotice } from "./RelayNotice";

export function Library({ data, relay, openProfile }: {
  data: DesktopData; relay: ReturnType<typeof useRelay> | null; openProfile: () => void;
}) {
  const { t } = useLanguage();
  const relayState = relay?.state;
  const connected = relayState?.status === "attached" ? relayState.connection : null;
  const unattached = useRelayNotice(relay?.issue ?? (relay?.stale ? { kind: "stale" } : null),
    relay && !relay.configured ? "relayNotConfigured" : "noRepo");
  const loading = relay?.configured && !relayState && (relay.busy || (!relay.stale && relay.issue === null));
  return (
    <>
      <header className="pane-header"><h1>{t("library")}</h1><RecordControl /></header>
      {loading ? <p className="loading" role="status">{t("loading")}</p> : relay && connected ? (
        <ConnectedLibrary key={JSON.stringify([relay.generation, connected.account.login, connected.repository.fullName])}
          data={data} relay={relay} repository={connected.repository.fullName} />
      ) : (
        <StatusPanel title={unattached} icon="library">
          <button type="button" className="button primary" onClick={openProfile}>{t("setUpSync")}</button>
        </StatusPanel>
      )}
    </>
  );
}

function ConnectedLibrary({ data, relay, repository }: {
  data: DesktopData; relay: ReturnType<typeof useRelay>; repository: string;
}) {
  const { t } = useLanguage();
  const [selected, setSelected] = useState<string | null>(null);
  const [list, setList] = useState<MeetingList | null>(null);
  const [issue, setIssue] = useState<{ error: unknown } | null>(null);
  const [reload, setReload] = useState(0);
  const { accept, readFailure, generation } = relay;
  const notice = useRelayNotice(issue?.error, "loadError");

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

  function retry() {
    setIssue(null);
    setReload((attempt) => attempt + 1);
  }
  if (list === null) return issue === null ? <p className="loading" role="status">{t("loading")}</p> : (
    <StatusPanel title={notice} icon="library">
      <button type="button" className="button" onClick={retry}>{t("tryAgain")}</button>
    </StatusPanel>
  );

  const meetings = list.kind === "empty" ? [] : list.meetings ?? [];
  const offline = list.kind === "offline";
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
      {meetings.length === 0 ? (!offline && <StatusPanel title={t("emptyMeetings")} detail={repository} icon="library" />) : (
        <div className="split-pane library-split" data-detail={selected !== null}>
          <section className="split-list">
            <div className="list-heading"><h2>{t("recordings")}</h2><p className="muted">{repository}</p></div>
            <ul className="action-list meeting-list">
              {meetings.map((meeting) => (
                <MeetingRow key={meeting.uid} meeting={meeting} active={selected === meeting.uid} select={() => setSelected(meeting.uid)} />
              ))}
            </ul>
          </section>
          <section className="split-detail">
            {selected ? (
              <SelectedMeeting key={selected} uid={selected} data={data} relay={relay} onBack={() => setSelected(null)} />
            ) : <StatusPanel title={t("selectMeeting")} icon="note" />}
          </section>
        </div>
      )}
    </>
  );
}

function MeetingRow({ meeting, active, select }: { meeting: MeetingSummary; active: boolean; select: () => void }) {
  const { lang, t } = useLanguage();
  return (
    <li>
      <button type="button" className="list-button meeting-row" aria-current={active || undefined} onClick={select}>
        <span className="meeting-row-main">
          <span className="source-label">{t(meetingSource(meeting.sourceRaw))}</span>
          <strong>{meeting.title}</strong>
          <span className="meeting-meta">
            <time dateTime={meeting.createdAt}>{dateAndTime(meeting.createdAt, lang)}</time>
            {meeting.duration !== null && <span>{duration(meeting.duration, lang)}</span>}
          </span>
        </span>
        <Icon name="chevron" />
      </button>
    </li>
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
  return (
    <>
      <button type="button" className="button detail-back" onClick={onBack}><Icon name="back" />{t("back")}</button>
      {issue !== null ? <StatusPanel title={notice} icon="note">
        <button type="button" className="button" onClick={() => { setIssue(null); setRetry((attempt) => attempt + 1); }}>{t("tryAgain")}</button>
      </StatusPanel> : read === null ? <p className="loading" role="status">{t("loading")}</p>
        : read.kind === "ready" ? <MeetingDetail meeting={read.meeting} data={data} />
          : <StatusPanel title={t(read.kind === "offline" ? "offline" : "loadError")} icon="note" />}
    </>
  );
}
