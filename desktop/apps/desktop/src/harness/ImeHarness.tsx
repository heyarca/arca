import { useEffect, useRef, useState } from "react";
import { Composer } from "../components/Composer";
import { useLanguage } from "../strings/language";
import "./ime.css";

export const imeHarnessMarker = "arca-e2e-ime-harness";

const copy = {
  en: {
    title: "Korean IME test harness",
    instruction: "Use synthetic text only. This test records input events and submitted drafts in this window.",
    clear: "Clear logs",
    loadDraft: "Load sample draft",
    sends: "Send events",
    events: "Input events",
    composing: "Composing",
    notComposing: "Not composing",
  },
  ko: {
    title: "한국어 입력기 테스트",
    instruction: "테스트용 텍스트만 입력하세요. 이 창에 입력 이벤트와 전송한 초안을 기록해요.",
    clear: "로그 지우기",
    loadDraft: "예시 초안 불러오기",
    sends: "전송 이벤트",
    events: "입력 이벤트",
    composing: "조합 중",
    notComposing: "조합 중 아님",
  },
};

const inputEvents = ["keydown", "keyup", "compositionstart", "compositionupdate", "compositionend", "beforeinput", "input"];
const diagnosticKeys = new Set(["Enter", "Escape", "Backspace", "Delete", "Tab", "Shift", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Process", "Unidentified", "HangulMode", "HanjaMode"]);
const sampleDraft = "한글 초안 / Latin / 🙂";

type SendEntry = { id: number; time: string; text: string; composing: boolean };
type InputEntry = { id: number; time: string; type: string; composing: boolean; details: string };

export function ImeHarness() {
  const { lang } = useLanguage();
  const t = copy[lang];
  const editorRegion = useRef<HTMLDivElement>(null);
  const composing = useRef(false);
  const sequence = useRef(0);
  const [sends, setSends] = useState<SendEntry[]>([]);
  const [events, setEvents] = useState<InputEntry[]>([]);
  const [draftVersion, setDraftVersion] = useState(0);

  function send(text: string) {
    const entry = { id: ++sequence.current, time: new Date().toISOString(), text, composing: composing.current };
    setSends((previous) => [...previous, entry]);
  }

  useEffect(() => {
    const region = editorRegion.current;
    if (!region) return;
    function record(event: Event) {
      if (!(event.target instanceof HTMLTextAreaElement)) return;
      if (event.type === "compositionstart") composing.current = true;
      else if (event.type === "compositionend") composing.current = false;
      let details = "";
      if (event instanceof KeyboardEvent) {
        // Only control keys are useful here. Do not record the raw characters typed.
        const key = event.key === " " ? "Space" : diagnosticKeys.has(event.key) ? event.key : "Other";
        details = `${key} isComposing=${event.isComposing} keyCode=${event.keyCode} shift=${event.shiftKey} repeat=${event.repeat}`;
      } else if (event instanceof InputEvent) {
        details = `${event.inputType} isComposing=${event.isComposing}`;
      }
      const entry = { id: ++sequence.current, time: new Date().toISOString(), type: event.type, composing: composing.current, details };
      setEvents((previous) => [...previous, entry]);
    }
    inputEvents.forEach((type) => region.addEventListener(type, record, true));
    return () => inputEvents.forEach((type) => region.removeEventListener(type, record, true));
  }, []);

  return (
    <main className="ime-harness" data-testid={imeHarnessMarker}>
      <header className="pane-header"><h1>{t.title}</h1><p>{t.instruction}</p></header>
      <div className="ime-harness-body">
        <div className="actions">
          <button type="button" className="button" data-testid="arca-e2e-ime-load-draft" onClick={() => {
            composing.current = false;
            setDraftVersion((previous) => previous + 1);
          }}>{t.loadDraft}</button>
          <button type="button" className="button" data-testid="arca-e2e-ime-clear" onClick={() => { setSends([]); setEvents([]); }}>{t.clear}</button>
        </div>
        <div ref={editorRegion} data-testid="arca-e2e-ime-editor">
          <Composer key={draftVersion} initialDraft={draftVersion ? sampleDraft : ""} onSend={send} />
        </div>
        <section><h2>{t.sends}</h2>
          <ol data-testid="arca-e2e-ime-sends" aria-live="polite">
            {sends.map(({ id, time, text, composing }) => (
              <li key={id} data-testid="arca-e2e-ime-send">
                <span>{id}</span> <time dateTime={time}>{time}</time> <span data-composing={composing}>{composing ? t.composing : t.notComposing}</span>
                <pre>{text}</pre>
              </li>
            ))}
          </ol>
        </section>
        <section><h2>{t.events}</h2>
          <ol data-testid="arca-e2e-ime-events">
            {events.map(({ id, time, type, composing, details }) => (
              <li key={id} data-composing={composing}><span>{id}</span> <time dateTime={time}>{time}</time> <code>{type} {details}</code></li>
            ))}
          </ol>
        </section>
      </div>
    </main>
  );
}
