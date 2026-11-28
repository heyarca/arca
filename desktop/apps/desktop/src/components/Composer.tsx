import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

export function Composer({ onSend, initialDraft = "" }: {
  onSend: (text: string) => void;
  initialDraft?: string;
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

  function send() {
    const field = editor.current;
    if (!field) return;
    if (composing.current) field.blur();
    const text = field.value;
    if (!text.trim()) return;
    onSend(text);
    field.value = "";
    setHasDraft(false);
  }

  function keyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key !== "Enter") return;
    const { isComposing, keyCode } = event.nativeEvent;
    if (composing.current || isComposing || keyCode === 229 || commitFrame.current !== null) return;
    if (event.shiftKey || event.altKey || event.ctrlKey || event.metaKey || event.repeat) return;
    event.preventDefault();
    send();
  }

  return (
    <div className="composer">
      <textarea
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
        rows={2}
      />
      <button type="button" className="button primary send-button" disabled={!hasDraft} onClick={send}>
        <Icon name="arrow" />{t("send")}
      </button>
    </div>
  );
}
