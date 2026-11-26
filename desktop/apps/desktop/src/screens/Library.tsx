import { useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { StatusPanel } from "../components/StatusPanel";
import { attachRefusal } from "../data/contract";
import type { DesktopData, MeetingList, MeetingRead, MeetingSummary } from "../data/contract";
import type { useRelay } from "../data/useRelay";
import { dateAndTime, duration } from "../strings/format";
import { useLanguage } from "../strings/language";
import { MeetingDetail, meetingSource } from "./MeetingDetail";
import { refusalLabels } from "./RelayAttach";

export function Library({ data, relay, openProfile }: {
  data: DesktopData; relay: ReturnType<typeof useRelay> | null; openProfile: () => void;
}) {
  const { t } = useLanguage();
  const relayState = relay?.state;
  const connected = relayState?.status === "attached" ? relayState.connection : null;
  const unattached = relayState?.status === "refused" ? refusalLabels[relayState.reason]
    : relayState?.status === "error" ? "syncError" : "noRepo";
  return (
    <>
      <header className="pane-header"><h1>{t("library")}</h1></header>
      {relay?.state.status === "loading" ? <p className="loading" role="status">{t("loading")}</p> : relay && connected ? (
        <ConnectedLibrary key={JSON.stringify([relay.generation, connected.account.login, connected.repository.fullName])}
          data={data} relay={relay} repository={connected.repository.fullName} />
      ) : (
        <StatusPanel title={t(unattached)} icon="library">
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
  const [list, setList] = useState<MeetingList | "error" | null>(null);
  const [reload, setReload] = useState(0);
  const { accept, fail, generation } = relay;

  useEffect(() => {
    let current = true;
    void data.listMeetings().then((result) => {
      if (current && accept(result) && result.generation === generation) setList(result.value);
    }, (error: unknown) => {
      if (!current) return;
      if (attachRefusal(error)) fail(error);
      else setList("error");
    });
    return () => { current = false; };
  }, [data, accept, fail, generation, reload]);

  if (list === null) return <p className="loading" role="status">{t("loading")}</p>;
  if (list === "error") return (
    <StatusPanel title={t("loadError")} icon="library">
      <button type="button" className="button" onClick={() => { setList(null); setReload((attempt) => attempt + 1); }}>{t("tryAgain")}</button>
    </StatusPanel>
  );

  const meetings = list.kind === "empty" ? [] : list.meetings ?? [];
  const offline = list.kind === "offline";
  return (
    <>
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
            <span>{duration(meeting.duration, lang)}</span>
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
  const [read, setRead] = useState<MeetingRead | "error" | null>(null);
  const { accept, fail, generation } = relay;
  useEffect(() => {
    let current = true;
    void data.readMeeting(uid).then((result) => {
      if (current && accept(result) && result.generation === generation) setRead(result.value);
    }, (error: unknown) => {
      if (!current) return;
      if (attachRefusal(error)) fail(error);
      else setRead("error");
    });
    return () => { current = false; };
  }, [data, uid, accept, fail, generation]);
  return (
    <>
      <button type="button" className="button detail-back" onClick={onBack}><Icon name="back" />{t("back")}</button>
      {read === null ? <p className="loading" role="status">{t("loading")}</p>
        : read !== "error" && read.kind === "ready" ? <MeetingDetail meeting={read.meeting} data={data} />
        : <StatusPanel title={t(read !== "error" && read.kind === "offline" ? "offline" : "loadError")} icon="note" />}
    </>
  );
}
