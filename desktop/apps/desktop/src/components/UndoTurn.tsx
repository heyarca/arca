import { useEffect, useRef, useState } from "react";
import type { DesktopData, RevertPreview } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

// `preview: null` is a turn in a plain folder: only the conversation can rewind there.
type Step = { type: "idle" | "loading" | "sending" } | { type: "confirm"; preview: RevertPreview | null }
  | { type: "poll"; request: string; paused: boolean; keep: boolean } | { type: "notice"; key: StringKey };

export function UndoTurn({ data, thread, run, busy, isolated, onDone }: {
  data: DesktopData; thread: string; run: string; busy: boolean; isolated: boolean;
  /** `kept` is true when the files were left as they were (the prompt can go back to the composer). */
  onDone: (partial: boolean, kept?: boolean) => void;
}) {
  const { t } = useLanguage();
  const [step, set] = useState<Step>({ type: "idle" });
  const done = useRef(onDone);
  done.current = onDone;
  const generation = useRef(0);
  useEffect(() => {
    if (busy) {
      generation.current++;
      set(prev => prev.type === "confirm" || prev.type === "loading" ? { type: "idle" } : prev);
    }
    return () => { generation.current++; };
  }, [busy]);
  useEffect(() => {
    if (step.type !== "poll" || step.paused || !data.revertStatus) return;
    let current = true;
    let timer: ReturnType<typeof setTimeout>;
    const { request, keep } = step;
    const check = async () => {
      try {
        const result = await data.revertStatus!(thread, run, request);
        if (!current) return;
        if (result.status === "pending") timer = setTimeout(() => void check(), 500);
        else if (result.status === "restored" || result.status === "partial") {
          set({ type: "idle" });
          if (keep) done.current(false, true);
          else done.current(result.status === "partial");
        } else set({ type: "notice", key: "undoFailed" });
      } catch { if (current) set({ type: "poll", request, paused: true, keep }); }
    };
    void check();
    return () => { current = false; clearTimeout(timer); };
  }, [data, thread, run, step]);
  const preview = async () => {
    if (busy) return;
    if (!isolated) { if (data.keepTurn) set({ type: "confirm", preview: null }); return; }
    if (!data.previewRevert) return;
    const id = ++generation.current;
    set({ type: "loading" });
    try {
      const result = await data.previewRevert(thread, run);
      if (id === generation.current) set({ type: "confirm", preview: result });
    } catch { if (id === generation.current) set({ type: "notice", key: "undoReviewError" }); }
  };
  const confirm = async (keep: boolean) => {
    if (busy || step.type !== "confirm") return;
    const checked = step.preview;
    if (keep ? !data.keepTurn : !data.revertTurn || !checked) return;
    set({ type: "sending" });
    try {
      const { requestId } = keep ? await data.keepTurn!(thread, run) : await data.revertTurn!(thread, run, checked!);
      set({ type: "poll", request: requestId, paused: false, keep });
    } catch { set({ type: "notice", key: "undoFailed" }); }
  };
  const files = step.type === "confirm" ? step.preview : null;
  return <div className="checkpoint-undo"><button className="changed-action" title={!isolated && !data.keepTurn ? t("undoShared") : undefined}
    disabled={busy || (!isolated && !data.keepTurn) || (step.type !== "idle" && step.type !== "notice")} onClick={() => void preview()}>{t("undoTurn")}</button>
    {step.type === "loading" && <small role="status">{t("diffLoading")}</small>}
    {step.type === "notice" && <small className="changed-note" role="status">{t(step.key)}</small>}
    {step.type === "confirm" && !busy && <section className="checkpoint-confirm" role="group" aria-label={t(files ? "undoConfirm" : "undoKeepConfirm")}>
      <p>{t(files ? "undoExplain" : "undoKeepExplain")}</p>
      {files && (files.files.length ? <ul>{files.files.map(path => <li key={path}><code>{path}</code></li>)}</ul> : <p>{t("undoNoFiles")}</p>)}
      {!!files?.possiblyCleaned?.length && <><p>{t("undoIgnored")}</p>
        <ul>{files.possiblyCleaned.map(path => <li key={path}><code>{path}</code></li>)}</ul></>}
      <button className="changed-action" onClick={() => set({ type: "idle" })}>{t("cancel")}</button>{" "}
      {data.keepTurn && <><button className="changed-action" onClick={() => void confirm(true)}>{t("undoKeepConfirm")}</button>{" "}</>}
      {files && <button className="changed-action" onClick={() => void confirm(false)}>{t("undoConfirm")}</button>}
    </section>}
    {(step.type === "sending" || (step.type === "poll" && !step.paused)) && <small role="status">{t("undoPending")}</small>}
    {step.type === "poll" && step.paused && <p role="status">{t("undoUnknown")}{" "}
      <button onClick={() => set({ ...step, paused: false })}>{t("undoCheck")}</button></p>}
  </div>;
}
