import { useEffect, useId, useRef, useState } from "react";
import type { ClipboardEvent, KeyboardEvent, ReactNode } from "react";
import type { ComposerAttachment } from "../data/attachments";
import { BUILTIN_ORDER, detectTrigger, hasMention, isNavigationCommand, isStandaloneSlash, mentionToken, removeMention, replaceTrigger, serializeMentions, type ComposerTrigger } from "../data/composerMenu";
import { useLanguage } from "../strings/language";
import { AttachmentStrip } from "./Attachments";
import { ComposerMenuList, useComposerMenu, workspaceOf, type ComposerMenuItem, type ComposerMenuSource } from "./ComposerMenu";
import { Icon } from "./Icon";

export function Composer({ onSend, initialDraft = "", disabled = false, followUp = false, voiceDraft, leading, trailing, stop, attachments = [], onAttach, onRemoveAttachment, menu }: {
  onSend: (text: string, steer?: boolean) => void | boolean | Promise<void | boolean>;
  initialDraft?: string;
  followUp?: boolean;
  disabled?: boolean;
  voiceDraft?: string;
  /** Controls in the lower toolbar, before and after the flexible spacer. */
  leading?: ReactNode;
  trailing?: ReactNode;
  /** While a task runs, Stop stays visible independently of draft actions. */
  stop?: () => void;
  /** Files above the field; the owner keeps them so a drop anywhere on the chat lands here too. */
  attachments?: ComposerAttachment[];
  onAttach?: (files: File[]) => void;
  onRemoveAttachment?: (key: string) => void;
  /** `@` files and `/` commands; without it the field is plain text. */
  menu?: ComposerMenuSource;
}) {
  const { t } = useLanguage();
  const editor = useRef<HTMLTextAreaElement>(null);
  const voiceEditor = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const editRevision = useRef(0);
  const commitFrame = useRef<number | null>(null);
  const [hasDraft, setHasDraft] = useState(() => initialDraft.trim().length > 0);
  const listId = useId();
  const [trigger, setTrigger] = useState<(ComposerTrigger & { standalone: boolean; atStart: boolean }) | null>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  // Files picked with `@`, while their `@path` is still in the field; they go out as file links,
  // and only in the workspace they were picked from.
  const [picked, setMentions] = useState<{ path: string; workspace: string }[]>([]);
  const workspace = menu ? workspaceOf(menu.scope) : "";
  const mentions = picked.filter((m) => m.workspace === workspace).map((m) => m.path);
  const triggerKey = trigger ? `${trigger.kind}:${trigger.start}:${trigger.query}` : null;
  const suggestions = useComposerMenu(menu, triggerKey === dismissed ? null : trigger, trigger?.standalone === true && attachments.length === 0);
  const open = Boolean(menu && trigger && triggerKey !== dismissed && (suggestions.items.length || suggestions.status));
  const current = Math.min(active, Math.max(0, suggestions.items.length - 1));

  function clearBoundary() {
    if (commitFrame.current !== null) {
      cancelAnimationFrame(commitFrame.current);
      commitFrame.current = null;
    }
  }

  useEffect(() => clearBoundary, []);

  /** Reads the caret's `@` or `/` word. Nothing opens while an IME is composing. */
  function track(field: HTMLTextAreaElement) {
    if (!menu) return;
    const token = composing.current || field.selectionStart !== field.selectionEnd ? null : detectTrigger(field.value, field.selectionStart);
    const next = token && { ...token, standalone: isStandaloneSlash(field.value, token), atStart: !field.value.slice(0, token.start).trim() };
    setTrigger((was) => {
      if (was?.kind !== next?.kind || was?.query !== next?.query || was?.standalone !== next?.standalone || was?.atStart !== next?.atStart) setActive(0);
      return was && next && was.kind === next.kind && was.query === next.query && was.start === next.start && was.end === next.end
        && was.standalone === next.standalone && was.atStart === next.atStart ? was : next;
    });
    if (!next) setDismissed(null);
  }

  function grow(field: HTMLTextAreaElement) {
    field.style.height = "auto";
    field.style.height = `${Math.min(field.scrollHeight, 168)}px`;
  }

  useEffect(() => {
    if (editor.current) grow(editor.current);
    if (voiceEditor.current) grow(voiceEditor.current);
  }, [initialDraft, voiceDraft]);

  function write(field: HTMLTextAreaElement, value: string, cursor: number) {
    editRevision.current++;
    field.value = value;
    grow(field);
    field.setSelectionRange(cursor, cursor);
    field.focus();
    setHasDraft(value.trim().length > 0);
    setMentions((list) => list.filter((m) => hasMention(value, m.path)));
    track(field);
  }

  function pick(item: ComposerMenuItem) {
    const field = editor.current;
    if (!field || !trigger) return;
    const put = (replacement: string) => {
      const next = replaceTrigger(field.value, trigger, replacement);
      write(field, next.text, next.cursor);
    };
    switch (item.kind) {
      case "file":
        put(mentionToken(item.path) + " ");
        setMentions((list) => list.some((m) => m.path === item.path && m.workspace === workspace) ? list : [...list, { path: item.path, workspace }]);
        return;
      case "builtin": {
        const run = menu?.builtins?.[item.id];
        if (!run) return;
        if (isNavigationCommand(item.id)) {
          if (attachments.length || !isStandaloneSlash(field.value, trigger)) return;
          write(field, "", 0);
        } else put("");
        run();
        return;
      }
      case "command": put(`/${item.name} `); return;
      case "skill": put(`$${item.name} `); return;
      case "arca": put(item.prompt); return;
    }
  }

  const submitting = useRef(false);
  function send(steer = false) {
    const field = editor.current;
    // One submit at a time: the draft stays in the field until the server accepts it.
    if (!field || disabled || submitting.current) return;
    if (composing.current) field.blur();
    const raw = field.value;
    if (!raw.trim() && attachments.length === 0) return;
    // An Arca command typed out in full (`/terminal`) runs instead of going to the chat as text, as
    // picking it would; one that leaves the chat waits until no files are attached.
    const command = BUILTIN_ORDER.find((id) => raw.trim() === "/" + id);
    const run = command && (attachments.length === 0 || !isNavigationCommand(command)) && menu?.builtins?.[command];
    if (run) {
      write(field, "", 0);
      setTrigger(null);
      run();
      return;
    }
    const revision = editRevision.current;
    const text = serializeMentions(raw, mentions);
    const clear = (accepted: void | boolean) => {
      if (accepted === false || editRevision.current !== revision || field.value !== raw) return;
      field.value = "";
      grow(field);
      setHasDraft(false);
      setMentions([]);
      setTrigger(null);
    };
    const accepted = steer ? onSend(text, true) : onSend(text);
    if (accepted instanceof Promise) {
      submitting.current = true;
      void accepted.then(clear, () => {}).finally(() => { submitting.current = false; });
    }
    else clear(accepted);
  }

  function keyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    const { isComposing, keyCode } = event.nativeEvent;
    const ime = composing.current || isComposing || keyCode === 229;
    if (open && !ime) {
      const plain = !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey;
      const count = suggestions.items.length;
      if ((event.key === "ArrowDown" || event.key === "ArrowUp") && plain && count) {
        event.preventDefault();
        setActive((current + (event.key === "ArrowDown" ? 1 : count - 1)) % count);
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setDismissed(triggerKey);
        return;
      }
      // Enter right after a composition ends is the IME's own; only a fresh one picks.
      if (((event.key === "Enter" && commitFrame.current === null && !event.repeat) || event.key === "Tab") && plain && count) {
        event.preventDefault();
        pick(suggestions.items[current]!);
        return;
      }
    }
    if (event.key !== "Enter") return;
    if (ime || commitFrame.current !== null) return;
    if (event.shiftKey || event.altKey || event.ctrlKey || (event.metaKey && !followUp) || event.repeat) return;
    event.preventDefault();
    send(event.metaKey);
  }

  // ⌘V of a screenshot or copied file attaches it; plain text pastes as usual.
  function paste(event: ClipboardEvent<HTMLTextAreaElement>) {
    const files = [...event.clipboardData.files];
    if (!onAttach || files.length === 0) return;
    event.preventDefault();
    onAttach(files);
  }

  const canSend = hasDraft || attachments.length > 0;
  return (<>
    {attachments.length > 0 && <AttachmentStrip items={attachments} onRemove={onRemoveAttachment} />}
    {mentions.length > 0 && <ul className="mention-chips" aria-label={t("mentionFiles")}>
      {mentions.map((path) => <li key={path} className="mention-chip" title={path}>
        <Icon name="note" /><span>{path.slice(path.lastIndexOf("/") + 1)}</span>
        <button type="button" aria-label={t("mentionRemove").replace("{name}", path)} onClick={() => {
          const field = editor.current;
          if (field) { const next = removeMention(field.value, path); write(field, next, next.length); }
        }}><Icon name="close" /></button>
      </li>)}
    </ul>}
    {(stop || (followUp && canSend && voiceDraft === undefined)) && <div className="composer-status-row" role="group" aria-label={t("chatTaskActions")}>
      {stop && <button type="button" className="composer-stop-task" onClick={stop}><Icon name="stop" />{t("chatStopTask")}</button>}
      {followUp && canSend && voiceDraft === undefined && <div className="composer-follow-up">
        <button type="button" disabled={disabled} onClick={() => send()}>{t("queueSend")}</button>
        <button type="button" disabled={disabled} onClick={() => send(true)}>{t("queueSendNow")}</button>
      </div>}
    </div>}
    <div className="composer">
      {open && <ComposerMenuList id={listId} items={suggestions.items} active={current} status={suggestions.status} truncated={suggestions.truncated}
        onHover={setActive} onPick={pick} />}
      <div className="composer-writing-row">
        {voiceDraft !== undefined && <textarea ref={voiceEditor} aria-label={t("talkToArca")} value={voiceDraft} readOnly rows={1} placeholder={t("talkToArca")} />}
        <textarea hidden={voiceDraft !== undefined} style={voiceDraft === undefined ? undefined : { display: "none" }}
        ref={editor}
        aria-label={t("talkToArca")}
        placeholder={t("talkToArca")}
        aria-autocomplete={menu ? "list" : undefined}
        aria-controls={open && suggestions.items.length ? listId : undefined}
        aria-activedescendant={open && suggestions.items.length ? `${listId}-${current}` : undefined}
        defaultValue={initialDraft}
        onInput={(event) => {
          const field = event.currentTarget;
          editRevision.current++;
          setHasDraft(field.value.trim().length > 0);
          grow(field);
          if (picked.length) setMentions((list) => list.filter((m) => hasMention(field.value, m.path)));
          track(field);
        }}
        onSelect={(event) => track(event.currentTarget)}
        onBlur={() => setTrigger(null)}
        onCompositionStart={() => {
          clearBoundary();
          composing.current = true;
          editRevision.current++;
          setTrigger(null);
        }}
        onCompositionEnd={(event) => {
          editRevision.current += 1;
          composing.current = false;
          clearBoundary();
          commitFrame.current = requestAnimationFrame(() => { commitFrame.current = null; });
          track(event.currentTarget);
        }}
        onKeyDown={keyDown}
        onPaste={paste}
        onKeyUp={(event) => { if (event.key === "Enter") clearBoundary(); }}
        disabled={disabled}
        rows={1}
        />
      </div>
      <div className="composer-tools">
        <div className="composer-tools-left">{leading}</div>
        <div className="composer-tools-right">{trailing}
          {!followUp && !stop && <button type="button" className="button primary send-button" disabled={disabled || voiceDraft !== undefined || !canSend} onClick={() => send()}>
            <Icon name="arrow" /><span className="visually-hidden">{t("send")}</span>
          </button>}
        </div>
      </div>
    </div>
  </>);
}
