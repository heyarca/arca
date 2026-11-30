import { useState } from "react";
import type { ChatActivity } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";

const KIND: Record<ChatActivity["type"], { label: StringKey; icon: IconName }> = {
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
export function WorkLog({ rows, running, onOpenThread }: { rows: ChatActivity[]; running: boolean; onOpenThread?: (id: string) => void }) {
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
        {shown.map((row) => <WorkRow key={row.id} row={row} onOpenThread={onOpenThread} />)}
        {all && rows.length > VISIBLE && <button type="button" className="work-more" onClick={() => setAll(false)}>{t("workShowLess")}</button>}
      </>}
    </div>
  );
}

function WorkRow({ row, onOpenThread }: { row: ChatActivity; onOpenThread?: (id: string) => void }) {
  const { t } = useLanguage();
  const [detail, setDetail] = useState(false);
  const kind = KIND[row.type];
  const text = row.type === "todo_list" ? "" : String(row.detail ?? row.title ?? "");
  const expandable = Boolean(row.output || row.result);
  const body = <>
    <span className="work-row-icon"><Icon name={kind.icon} /></span>
    <span className="work-row-text" title={text}><b>{t(kind.label)}</b>{row.type === "command_execution" ? <code>{text}</code> : text}</span>
  </>;
  return (
    <div className="work-row">
      {expandable ? <button type="button" className="work-row-main" aria-expanded={detail} onClick={() => setDetail(!detail)}>{body}</button> : body}
      <span className="work-row-meta">
        {row.additions != null && <span className="add">{`+${row.additions}`}</span>}
        {row.deletions != null && <span className="del">{`−${row.deletions}`}</span>}
        {row.exitCode != null && row.exitCode !== 0 && <span>{t("workExit").replace("{code}", String(row.exitCode))}</span>}
        {row.childThreadId && /^[0-9a-f]{64}$/.test(row.childThreadId) && onOpenThread && <button type="button" className="work-open" onClick={() => onOpenThread(row.childThreadId!)}>{t("workOpenWorker")}</button>}
        <span className="work-status" data-status={row.status ?? "idle"} aria-label={row.status ?? ""} />
      </span>
      {detail && <pre className="work-output">{row.output || row.result}</pre>}
    </div>
  );
}
