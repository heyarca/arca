import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

export function Composer({ onSend, initialDraft = "", disabled = false, followUp = false, voiceDraft, leading, trailing, stop }: {
  onSend: (text: string, steer?: boolean) => void | boolean | Promise<void | boolean>;
  initialDraft?: string;
  followUp?: boolean;
  disabled?: boolean;
  voiceDraft?: string;
  /** Controls before the field (the chat's attach menu) and before Send (model picker, mic). */
  leading?: ReactNode;
  trailing?: ReactNode;
  /** While a reply streams and the engine can stop it, the round button becomes Stop. */
  stop?: () => void;
}) {
  const { t } = useLanguage();
  const editor = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const commitFrame = useRef<number | null>(null);
  const [hasDraft, setHasDraft] = useState(() => initialDraft.trim().length > 0);

  function clearBoundary() {
    if (commitFrame.current !== null) {
      cancelAnimationFrame(commitFrame.current);
      commitFrame.current = null;
    }
  }

  useEffect(() => clearBoundary, []);

  const submitting = useRef(false);
  function send(steer = false) {
    const field = editor.current;
    if (!field || disabled || (followUp && submitting.current)) return;
    if (composing.current) field.blur();
    const text = field.value;
    if (!text.trim()) return;
    const clear = (accepted: void | boolean) => {
      if (accepted === false || field.value !== text) return;
      field.value = "";
      setHasDraft(false);
    };
    const accepted = steer ? onSend(text, true) : onSend(text);
    if (accepted instanceof Promise) {
      submitting.current = followUp;
      void accepted.then(clear, () => {}).finally(() => { submitting.current = false; });
    }
    else clear(accepted);
  }

  function keyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key !== "Enter") return;
    const { isComposing, keyCode } = event.nativeEvent;
    if (composing.current || isComposing || keyCode === 229 || commitFrame.current !== null) return;
    if (event.shiftKey || event.altKey || event.ctrlKey || (event.metaKey && !followUp) || event.repeat) return;
    event.preventDefault();
    send(event.metaKey);
  }

  return (
    <div className="composer">
      {leading}
      {voiceDraft !== undefined && <textarea aria-label={t("talkToArca")} value={voiceDraft} readOnly rows={1} placeholder={t("talkToArca")} />}
      <textarea hidden={voiceDraft !== undefined} style={voiceDraft === undefined ? undefined : { display: "none" }}
        ref={editor}
        aria-label={t("talkToArca")}
        placeholder={t("talkToArca")}
        defaultValue={initialDraft}
        onInput={(event) => setHasDraft(event.currentTarget.value.trim().length > 0)}
        onCompositionStart={() => {
          clearBoundary();
          composing.current = true;
        }}
        onCompositionEnd={() => {
          composing.current = false;
          clearBoundary();
          commitFrame.current = requestAnimationFrame(() => { commitFrame.current = null; });
        }}
        onKeyDown={keyDown}
        onKeyUp={(event) => { if (event.key === "Enter") clearBoundary(); }}
        disabled={disabled}
        rows={1}
      />
      {trailing}
      {stop && (!followUp || !hasDraft) ? <button type="button" className="button primary send-button" onClick={stop} aria-label={t("chatStop")} title={t("chatStop")}>
        <Icon name="stop" />
      </button> : <button type="button" className="button primary send-button" disabled={disabled || voiceDraft !== undefined || !hasDraft} onClick={() => send()}>
        <Icon name="arrow" /><span className="visually-hidden">{t(followUp ? "queueSend" : "send")}</span>
      </button>}
    </div>
  );
}
