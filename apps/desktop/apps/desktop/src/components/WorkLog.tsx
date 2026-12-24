import { useEffect, useId, useState } from "react";
import type { ChatActivity, DesktopData, WorkOutput } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";

export const KIND: Record<ChatActivity["type"], { label: StringKey; icon: IconName }> = {
  command_execution: { label: "workCommand", icon: "terminal" },
  file_change: { label: "workFileChange", icon: "edit" },
  file_search: { label: "workFileSearch", icon: "search" },
  web_search: { label: "workWebSearch", icon: "globe" },
  dynamic_tool: { label: "workTool", icon: "sparkles" },
  subagent: { label: "workSubagent", icon: "bolt" },
  todo_list: { label: "workTodo", icon: "check" },
};
const VISIBLE = 4;

/// T3's work log in Arca's chat: one compact row per command, edit, search, tool or worker.
/// A finished turn collapses to a summary; a running turn shows its latest rows.
type Reader = { threadId?: string; data?: Pick<DesktopData, "workOutput" | "copyMarkdownCode" | "stopSubagent"> };

export function WorkLog({ rows, running, onOpenThread, threadId, data }: { rows: ChatActivity[]; running: boolean; onOpenThread?: (id: string) => void } & Reader) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  if (rows.length === 0) return null;
  const expanded = running || open;
  const shown = all ? rows : rows.slice(-VISIBLE);
  return (
    <div className="work-log" aria-label={t("workLog")}>
      <button type="button" className="work-log-head" aria-expanded={expanded} onClick={() => setOpen(!open)} disabled={running}>
        <span className="work-chevron"><Icon name="chevron" /></span>
        {`${t("workLog")} · ${t("workSteps").replace("{count}", String(rows.length))}`}
      </button>
      {expanded && <>
        {!all && rows.length > VISIBLE && <button type="button" className="work-more" onClick={() => setAll(true)}>{t("workShowAll").replace("{count}", String(rows.length))}</button>}
        {shown.map((row) => <WorkRow key={row.id} row={row} onOpenThread={onOpenThread} threadId={threadId} data={data} />)}
        {all && rows.length > VISIBLE && <button type="button" className="work-more" onClick={() => setAll(false)}>{t("workShowLess")}</button>}
      </>}
    </div>
  );
}

function WorkRow({ row, onOpenThread, threadId, data }: { row: ChatActivity; onOpenThread?: (id: string) => void } & Reader) {
  const { t } = useLanguage();
  const [detail, setDetail] = useState(false);
  const [stopping, setStopping] = useState(false);
  const panel = useId();
  const kind = KIND[row.type];
  const command = row.type === "command_execution";
  const text = row.type === "todo_list" ? "" : String(row.detail ?? row.title ?? "");
  const todo = row.type === "todo_list" && Boolean(row.steps?.length);
  const expandable = command || todo || Boolean(row.output || row.result);
  const body = <>
    <span className="work-row-icon"><Icon name={kind.icon} /></span>
    <span className="work-row-text" title={text}><b>{t(kind.label)}</b>{command ? <code>{text}</code> : text}</span>
  </>;
  return (
    <div className="work-row">
      {expandable ? <button type="button" className="work-row-main" aria-expanded={detail} aria-controls={detail ? panel : undefined} onClick={() => setDetail(!detail)}>{body}</button> : body}
      <span className="work-row-meta">
        {row.additions != null && <span className="add">{`+${row.additions}`}</span>}
        {row.deletions != null && <span className="del">{`−${row.deletions}`}</span>}
        {row.exitCode != null && row.exitCode !== 0 && <span>{t("workExit").replace("{code}", String(row.exitCode))}</span>}
        {row.childThreadId && /^[0-9a-f]{64}$/.test(row.childThreadId) && onOpenThread && <button type="button" className="work-open" onClick={() => onOpenThread(row.childThreadId!)}>{t("workOpenWorker")}</button>}
        {row.type === "subagent" && (row.status === "running" || row.status === "waiting") && row.childThreadId && threadId && data?.stopSubagent
          && <button type="button" className="work-open" disabled={stopping} onClick={async () => {
            setStopping(true);
            try { await data.stopSubagent!(threadId, row.childThreadId!); } catch { /* the row stays; Stop can be pressed again */ }
            setStopping(false);
          }}>{t("workStopWorker")}</button>}
        <span className="work-status" data-status={row.status ?? "idle"} aria-label={row.status ?? ""} />
      </span>
      {detail && (command
        ? <CommandDetail id={panel} row={row} command={text} threadId={threadId} data={data} />
        : todo ? <ol id={panel} className="work-todo">{row.steps!.map((step, i) =>
          <li key={i} data-status={step.status}><span aria-hidden="true" className="work-todo-mark" />{step.text}</li>)}</ol>
          : <pre id={panel} className="work-output">{row.output || row.result}</pre>)}
    </div>
  );
}

type Loaded = { state: "loading" } | { state: "error" } | ({ state: "done" } & WorkOutput);

/// The whole command and its output. The engine leaves command output out of thread
/// snapshots, so the output is read for this one row when it opens.
function CommandDetail({ id, row, command, threadId, data }: { id: string; row: ChatActivity; command: string } & Reader) {
  const { t } = useLanguage();
  const read = data?.workOutput;
  const [loaded, setLoaded] = useState<Loaded>(() => row.hasOutput
    ? { state: "loading" }
    : { state: "done", output: row.output ?? null, outputTruncated: false, exitCode: row.exitCode });
  // A command still running keeps its open output current (T3 streams it; this reads it each second).
  const running = row.status === "running" || row.status === "pending";
  useEffect(() => {
    if (!row.hasOutput) return;
    if (!read || !threadId) { setLoaded({ state: "error" }); return; }
    let live = true;
    const load = (first: boolean) => {
      if (first) setLoaded({ state: "loading" });
      read(threadId, row.id).then(
        (value) => { if (live) setLoaded({ state: "done", ...value }); },
        () => { if (live && first) setLoaded({ state: "error" }); },
      );
    };
    load(true);
    const timer = running ? setInterval(() => load(false), 1000) : undefined;
    return () => { live = false; clearInterval(timer); };
  }, [read, threadId, row.id, row.hasOutput, row.status, running]);
  const exitCode = (loaded.state === "done" ? loaded.exitCode : null) ?? row.exitCode;
  const output = loaded.state === "done" ? loaded.output : null;
  return (
    <div id={id} className="work-detail">
      <div className="work-detail-head">
        <span>{t("workCommandLabel")}</span>
        <CopyText text={command} label={t("workCopyCommand")} data={data} />
      </div>
      <pre className="work-command">{command}</pre>
      <div className="work-detail-head">
        <span>{t("workOutputLabel")}{exitCode != null && ` · ${t("workExit").replace("{code}", String(exitCode))}`}</span>
        {output && <CopyText text={output} label={t("workCopyOutput")} data={data} />}
      </div>
      {loaded.state === "loading" ? <p className="work-detail-note" role="status">{t("loading")}</p>
        : loaded.state === "error" ? <p className="work-detail-note" role="alert">{t("workOutputError")}</p>
          : output ? <>
            <pre className="work-output">{output}</pre>
            {loaded.outputTruncated && <p className="work-detail-note">{t("workOutputTruncated")}</p>}
          </>
            : <p className="work-detail-note">{t("workNoOutput")}</p>}
    </div>
  );
}

function CopyText({ text, label, data }: { text: string; label: string } & Pick<Reader, "data">) {
  const { t } = useLanguage();
  const [copied, setCopied] = useState<"copied" | "clipboardUnavailable" | null>(null);
  if (!data) return null;
  return <span className="work-copy">
    {copied && <small role="status">{t(copied)}</small>}
    <button type="button" className="changed-action" aria-label={label} onClick={async () => {
      try { await data.copyMarkdownCode(text); setCopied("copied"); } catch { setCopied("clipboardUnavailable"); }
    }}>{t("copyCode")}</button>
  </span>;
}
