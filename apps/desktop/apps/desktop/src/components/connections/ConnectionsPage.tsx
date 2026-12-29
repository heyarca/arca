import { useEffect, useRef, useState } from "react";
import { Icon } from "../Icon";
import { APP_MARKS } from "../../assets/appMarks";
import { signInUrl, type AppId, type Verdict } from "../../data/connections";
import type { DesktopData } from "../../data/contract";
import { useLanguage } from "../../strings/language";
import "../../styles/connections.css";

type Props = { data: DesktopData; card?: string; latest?: boolean; respond?: (text: string) => Promise<boolean> };
const google = "GOOGLECALENDAR";
const mac = "MACCALENDAR";

function useCalendar({ data, card, latest, respond }: Props, toolkit: AppId) {
  const api = data.connections!;
  const [status, set] = useState<Verdict>({});
  const [waiting, wait] = useState(false);
  const ticket = useRef("");
  const revision = useRef(0);
  const resume = useRef(respond);
  const { lang } = useLanguage();
  useEffect(() => { resume.current = latest ? respond : undefined; }, [latest, respond]);
  const timer = useRef<number>(0);
  const deadline = useRef<number>(0);
  function stop(cancel = false) {
    const attempt = ticket.current;
    ticket.current = "";
    window.clearTimeout(timer.current);
    window.clearTimeout(deadline.current);
    if (attempt && cancel) void api("check", { toolkit, attempt, cancel }).catch(() => {});
  }
  useEffect(() => {
    let active = true;
    const refresh = () => {
      if (ticket.current) return;
      const id = ++revision.current;
      void api("check", { toolkit }).catch(() => ({ reason: "offline" })).then(v => {
        if (active && !ticket.current && id === revision.current) set(old => v.reason ? { ...old, ...v } : v);
      });
    };
    refresh();
    window.addEventListener("focus", refresh);
    return () => {
      active = false;
      window.removeEventListener("focus", refresh);
      stop(true);
    };
  }, [api, toolkit]);
  function cancel(reason?: string) {
    stop(true);
    wait(false);
    set(v => ({ ...v, reason }));
  }
  function start(disconnect = false) {
    if (ticket.current) return;
    revision.current++;
    const attempt = ticket.current = crypto.randomUUID();
    const request = { toolkit, attempt, card, shown: status.choice ?? null, relink: status.reason === "refused" };
    wait(true);
    let last = "expired";
    deadline.current = window.setTimeout(() => cancel(last), 120000);
    async function check(action: Parameters<typeof api>[0]) {
      try {
        const v = await api(action, request);
        if (ticket.current !== attempt) return;
        if (v.reason && !(action === "check" && v.reason === "offline")) {
          stop();
          wait(false);
          set(v.state ? v : { ...status, reason: v.reason });
          return;
        }
        if (v.state === "pending" || v.reason) {
          if (v.reason) last = v.reason;
          if (v.url) {
            if (!signInUrl(v.url)) { cancel("invalid"); return; }
            try { await data.openMarkdownLink(v.url); } catch { if (ticket.current === attempt) cancel("offline"); return; }
          }
          if (ticket.current === attempt) timer.current = window.setTimeout(() => void check("check"), 2500);
          return;
        }
        stop();
        set(v);
        wait(false);
        if (v.state === "on" && !disconnect && resume.current) {
          const name = toolkit === google ? "Google Calendar" : lang === "ko" ? "이 Mac의 캘린더" : "Calendar on this Mac";
          const sent = await resume.current(lang === "ko" ? name + " 연결을 마쳤어요. 앞서 물어본 일정을 알려 주세요." : "I connected " + name + ". Please answer my calendar question.");
          if (!sent) set({ ...v, reason: "ask" });
        }
      } catch {
        if (ticket.current !== attempt) return;
        last = "offline";
        if (action === "disconnect") cancel(last);
        else timer.current = window.setTimeout(() => void check("check"), 2500);
      }
    }
    void check(disconnect ? "disconnect" : "connect");
  }
  return { status, waiting, start, cancel };
}

function CalendarCard(props: Props & { app: AppId }) {
  const { app, card } = props;
  const { lang } = useLanguage();
  const ko = lang === "ko";
  const local = app === mac;
  const name = local ? ko ? "이 Mac의 캘린더" : "Calendar on this Mac" : "Google Calendar";
  const { status: v, waiting, start, cancel } = useCalendar(props, app);
  const [confirm, ask] = useState(false);
  useEffect(() => ask(false), [v.choice?.generation]);
  const on = v.state === "on";
  const secondary = local && card;
  const reasons: Record<string, string> = {
    offline: ko ? "연결을 확인할 수 없어요. 다시 시도해 주세요." : "Couldn’t check access. Try again.",
    refused: local ? ko ? "시스템 설정에서 Arca의 캘린더 접근을 허용해 주세요." : "Allow Calendar access in System Settings."
      : ko ? "캘린더를 읽을 수 없어요. 다시 로그인해 주세요." : "Couldn’t read your calendar. Sign in again.",
    expired: ko ? "연결 시간이 지났어요. 다시 시도해 주세요." : "The request expired. Try again.",
    storage: ko ? "캘린더 설정을 읽을 수 없어요." : "Can’t read calendar settings.",
    signedOut: ko ? "먼저 Arca에 로그인해 주세요." : "Sign in to Arca first.",
    changed: ko ? "다른 창에서 설정을 바꿨어요. 현재 연결을 확인해 주세요." : "Another window changed this setting. Check the current account.",
    ask: ko ? "일정을 한 번 더 물어봐 주세요." : "Please ask your question again.",
  };
  const info = waiting ? local ? ko ? "권한 확인 중…" : "Checking access…" : ko ? "연결 확인 중…" : "Checking connection…"
    : v.reason ? reasons[v.reason] ?? (ko ? "연결하지 못했어요." : "Couldn’t connect.")
    : on ? v.choice?.name || (ko ? "사용 중" : "On")
    : v.state === "off" ? ko ? "채팅과 회의에서 사용 안 함" : "Off for chat and meetings"
    : v.state === "unchecked" ? card ? ko ? "질문한 날짜의 일정만 확인해요." : "Only the day you ask about." : ko ? "채팅에서 사용 안 함 · 회의 설정 유지" : "Off for chat · Meetings unchanged"
    : ko ? "설정 확인 중…" : "Checking settings…";
  const button = secondary ? ko ? "이 Mac의 캘린더 사용" : "Use this Mac’s Calendar"
    : v.reason === "refused" && !local ? ko ? "다시 로그인" : "Sign in again"
    : v.reason ? ko ? "다시 시도" : "Retry" : local ? ko ? "사용하기" : "Turn on" : ko ? "Google Calendar 연결" : "Connect Google Calendar";
  const mark = APP_MARKS.GOOGLECALENDAR;
  return <div className={secondary ? "connection-mac" : "connection-head"} data-phase={waiting ? "waiting" : v.state}>
    {!secondary && (local ? <Icon name="calendar" /> : <svg className="connection-mark" width="22" height="22" viewBox="0 0 24 24" aria-hidden="true"><path fill={mark.color!} d={mark.path} /></svg>)}
    {!secondary && <div className="connection-text"><strong>{name}</strong>
      <span className="connection-status" data-tone={v.reason ? "warn" : "quiet"} role="status">{info}</span>
      {v.reason && v.choice?.id && <span className="connection-note">{v.choice.name || v.choice.id}</span>}
    </div>}
    <div className="connection-actions">
      {waiting ? <button className="text-button" onClick={() => cancel()}>{ko ? "취소" : "Cancel"}</button>
        : !on && v.reason !== "storage" && <button className={secondary ? "text-button" : "button primary"} onClick={() => start()} disabled={!v.state && !v.reason}>{button}</button>}
      {!card && !waiting && v.state && v.state !== "off" && (confirm ?
        <><button className="button danger" onClick={() => { ask(false); start(true); }}>{ko ? "채팅과 회의에서 끄기" : "Turn off for chat and meetings"}</button>
          <button className="text-button" onClick={() => ask(false)}>{ko ? "취소" : "Cancel"}</button></>
        : <button className="text-button" onClick={() => ask(true)}>{ko ? "연결 끊기" : "Disconnect"}</button>)}
    </div>
    {secondary && (v.reason || waiting || on) && <span role="status">{name + " · " + info}</span>}
  </div>;
}

function Details() {
  const ko = useLanguage().lang === "ko";
  return <details className="connection-note">
    <summary>{ko ? "Arca가 읽는 정보" : "What Arca reads"}</summary>
    <p>{ko ? "질문한 날짜의 일정 시간과 제목, 참석자 이름을 이 채팅의 모델에 보내요. 대화에는 남지만 기억에는 저장하지 않아요. 답하지 않은 초대는 시간만 보내요."
      : "Event times, titles and guest names for the requested day go to this chat’s model. They stay in the chat and aren’t saved to memory. Unanswered invitations show only the time."}</p>
    <p>{ko ? "Google은 더 넓은 권한을 요청할 수 있어요. Mac은 캘린더 전체 접근 권한이 필요해요. 회의록에는 초대 명단을 참고해요. 여기서 끄면 이 Mac의 채팅과 회의에서 사용을 멈춰요. 계정 권한은 그대로예요."
      : "Google may request broader permissions. macOS requires Full Calendar Access. Meeting notes use invitees. Disconnect stops use in chat and meetings on this Mac. Provider permissions remain."}</p>
  </details>;
}
export function ChatConnect(props: Props) {
  return props.data.connections && <section className="connection" data-variant="chat">
    <CalendarCard {...props} app={google} /><CalendarCard {...props} app={mac} /><Details />
  </section>;
}
export function ConnectionsPage(props: Props) {
  const { t } = useLanguage();
  return <div className="connections-page"><h2>{t("settingsUi.connections")}</h2>
    {[google, mac].map(app => <section className="connection" key={app}><CalendarCard {...props} app={app as AppId} /></section>)}
    <Details />
  </div>;
}
