import { useEffect, useRef, useState } from "react";
import type { DesktopData, RevertPreview } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

type Step = { type: "idle" | "loading" | "sending" } | { type: "confirm"; preview: RevertPreview }
  | { type: "poll"; request: string; paused: boolean } | { type: "notice"; key: StringKey };

export function UndoTurn({ data, thread, run, busy, isolated, onDone }: {
  data: DesktopData; thread: string; run: string; busy: boolean; isolated: boolean;
  onDone: (partial: boolean) => void;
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
    const request = step.request;
    const check = async () => {
      try {
        const result = await data.revertStatus!(thread, run, request);
        if (!current) return;
        if (result.status === "pending") timer = setTimeout(() => void check(), 500);
        else if (result.status === "restored" || result.status === "partial") {
          set({ type: "idle" });
          done.current(result.status === "partial");
        } else set({ type: "notice", key: "undoFailed" });
      } catch { if (current) set({ type: "poll", request, paused: true }); }
    };
    void check();
    return () => { current = false; clearTimeout(timer); };
  }, [data, thread, run, step]);
  const preview = async () => {
    if (!data.previewRevert || busy) return;
    const id = ++generation.current;
    set({ type: "loading" });
    try {
      const result = await data.previewRevert(thread, run);
      if (id === generation.current) set({ type: "confirm", preview: result });
    } catch { if (id === generation.current) set({ type: "notice", key: "undoReviewError" }); }
  };
  const confirm = async () => {
    if (!data.revertTurn || busy || step.type !== "confirm") return;
    set({ type: "sending" });
    try {
      const { requestId } = await data.revertTurn(thread, run, step.preview);
      set({ type: "poll", request: requestId, paused: false });
    } catch { set({ type: "notice", key: "undoFailed" }); }
  };
  return <div className="checkpoint-undo"><button className="changed-action" title={!isolated ? t("undoShared") : undefined}
    disabled={!isolated || busy || (step.type !== "idle" && step.type !== "notice")} onClick={() => void preview()}>{t("undoTurn")}</button>
    {step.type === "loading" && <small role="status">{t("diffLoading")}</small>}
    {step.type === "notice" && <small className="changed-note" role="status">{t(step.key)}</small>}
    {step.type === "confirm" && !busy && <section className="checkpoint-confirm" role="group" aria-label={t("undoConfirm")}>
      <p>{t("undoExplain")}</p>{step.preview.files.length ? <ul>{step.preview.files.map(path => <li key={path}><code>{path}</code></li>)}</ul> : <p>{t("undoNoFiles")}</p>}
      {!!step.preview.possiblyCleaned?.length && <><p>{t("undoIgnored")}</p>
        <ul>{step.preview.possiblyCleaned.map(path => <li key={path}><code>{path}</code></li>)}</ul></>}
      <button className="changed-action" onClick={() => set({ type: "idle" })}>{t("cancel")}</button>{" "}
      <button className="changed-action" onClick={() => void confirm()}>{t("undoConfirm")}</button>
    </section>}
    {(step.type === "sending" || (step.type === "poll" && !step.paused)) && <small role="status">{t("undoPending")}</small>}
    {step.type === "poll" && step.paused && <p role="status">{t("undoUnknown")}{" "}
      <button onClick={() => set({ ...step, paused: false })}>{t("undoCheck")}</button></p>}
  </div>;
}
