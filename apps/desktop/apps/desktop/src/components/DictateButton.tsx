import { Icon } from "./Icon";
import { useLanguage } from "../strings/language";
import type { DictationPhase, useDictation } from "./talk/useDictation";
import type { StringKey } from "../strings/catalog";
import "../styles/talk.css";

const STATUS: Record<DictationPhase, StringKey> = { starting: "talkPreparing", listening: "talkListening", writing: "dictateWriting" };

/** The microphone of the message box: what is said is written where the caret is. */
export function DictateButton({ dictation, disabled, onStart }: { dictation: ReturnType<typeof useDictation>; disabled: boolean; onStart: () => void }) {
  const { t } = useLanguage();
  const { phase } = dictation;
  const label = t(phase === "writing" ? "cancel" : phase ? "dictateStop" : "dictate");
  return <button type="button" className="composer-talk" data-phase={phase ?? undefined} title={label} aria-label={label} aria-pressed={phase !== null}
    disabled={!phase && disabled} onClick={() => { if (!phase) onStart(); dictation.toggle(); }}>
    {phase ? <span className="talk-meter" ref={dictation.meter} aria-hidden="true"><i/><i/><i/><i/><i/></span> : <Icon name="mic" />}
    <span className="visually-hidden" role="status">{phase && t(STATUS[phase])}</span>
  </button>;
}
