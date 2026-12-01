import { useEffect, useRef, useState } from "react";
import type { DesktopData, RevertPreview } from "../data/contract";
import { useLanguage } from "../strings/language";

type Step = { type: "idle" | "loading" | "sending" | "previewError" | "sendError" } | { type: "confirm"; preview: RevertPreview };

export function UndoTurn({ data, thread, run, busy, isolated, onStarted }: {
  data: DesktopData; thread: string; run: string; busy: boolean; isolated: boolean;
  onStarted: (request: string) => void;
}) {
  const { t } = useLanguage();
  const [step, set] = useState<Step>({ type: "idle" });
  const generation = useRef(0);
  useEffect(() => {
    if (busy) {
      generation.current++;
      set(prev => prev.type === "confirm" || prev.type === "loading" ? { type: "idle" } : prev);
    }
    return () => { generation.current++; };
  }, [busy]);
  const preview = async () => {
    if (!data.previewRevert || busy) return;
    const id = ++generation.current;
    set({ type: "loading" });
    try {
      const result = await data.previewRevert(thread, run);
      if (id === generation.current) set({ type: "confirm", preview: result });
    } catch { if (id === generation.current) set({ type: "previewError" }); }
  };
  const confirm = async () => {
    if (!data.revertTurn || busy || step.type !== "confirm") return;
    set({ type: "sending" });
    try {
      const { requestId } = await data.revertTurn(thread, run, step.preview);
      onStarted(requestId);
      set({ type: "idle" });
    } catch { set({ type: "sendError" }); }
  };
  return <div className="checkpoint-undo"><button className="changed-action" title={!isolated ? t("undoShared") : undefined}
    disabled={!isolated || busy || (step.type === "loading" || step.type === "sending" || step.type === "confirm")} onClick={() => void preview()}>{t("undoTurn")}</button>
    {step.type === "loading" && <small role="status">{t("diffLoading")}</small>}
    {step.type === "previewError" && <small className="changed-note" role="status">{t("undoReviewError")}</small>}
    {step.type === "sendError" && <small className="changed-note" role="status">{t("undoFailed")}</small>}
    {step.type === "confirm" && !busy && <section className="checkpoint-confirm" role="group" aria-label={t("undoConfirm")}>
      <p>{t("undoExplain")}</p>{step.preview.files.length ? <ul>{step.preview.files.map(path => <li key={path}><code>{path}</code></li>)}</ul> : <p>{t("undoNoFiles")}</p>}
      {!!step.preview.possiblyCleaned?.length && <><p>{t("undoIgnored")}</p>
        <ul>{step.preview.possiblyCleaned.map(path => <li key={path}><code>{path}</code></li>)}</ul></>}
      <button className="changed-action" onClick={() => set({ type: "idle" })}>{t("cancel")}</button>{" "}
      <button className="changed-action" onClick={() => void confirm()}>{t("undoConfirm")}</button>
    </section>}
    {step.type === "sending" && <small role="status">{t("undoPending")}</small>}
  </div>;
}
