import { useEffect, useRef, useState } from "react";
import type { DesktopData, RevertPreview } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

// `preview: null` is a turn in a plain folder: only the conversation can rewind there.
type Step = { type: "idle" | "loading" | "sending" } | { type: "confirm"; preview: RevertPreview | null }
  | { type: "notice"; key: StringKey };

export function UndoTurn({ data, thread, run, busy, isolated, onStarted }: {
  data: DesktopData; thread: string; run: string; busy: boolean; isolated: boolean;
  onStarted: (request: string, kept: boolean) => void;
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
      onStarted(requestId, keep);
      set({ type: "idle" });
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
    {step.type === "sending" && <small role="status">{t("undoPending")}</small>}
  </div>;
}
