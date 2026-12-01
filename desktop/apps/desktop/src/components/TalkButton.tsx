import { Icon } from "./Icon";
import { useLanguage } from "../strings/language";
import type { useTalk } from "./talk/useTalk";
import "../styles/talk.css";

export function TalkButton({ talk, disabled }: { talk: ReturnType<typeof useTalk>; disabled: boolean }) {
  const { t } = useLanguage();
  const { phase } = talk;
  const label = phase ? t(({ preparing: "talkPreparing", listening: "talkListening", thinking: "talkThinking", speaking: "talkSpeaking" } as const)[phase]) : t("talkStart");
  return <button type="button" className="composer-talk" data-live={Boolean(phase)} title={t(phase ? "talkStop" : "talkStart") + " (⌥Space)"}
    aria-label={t(phase ? "talkStop" : "talkStart")} aria-pressed={Boolean(phase)} disabled={!phase && disabled} onClick={() => void talk.toggle()}>
    {phase ? <span className="talk-meter" ref={talk.meter} aria-hidden="true"><i/><i/><i/><i/><i/></span> : <Icon name="wave" />}
    <span role="status">{label}</span>{phase && <Icon name="stop" />}
  </button>;
}
