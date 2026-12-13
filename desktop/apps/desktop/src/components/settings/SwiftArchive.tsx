import { useEffect, useRef, useState } from "react";
import type { LegacyArchiveData, LegacyArchiveItem, LegacyArchiveReview, LegacyArchiveSummary } from "../../data/legacyArchive";
import { formatBytes } from "../../data/admin";
import { useLanguage } from "../../strings/language";
import { dateAndTime } from "../../strings/format";
import "../../styles/settings-admin.css";
import "../../styles/swift-archive.css";

type Page = Awaited<ReturnType<LegacyArchiveData["search"]>>;

/** History is text, not executable Markdown, model context or a live work queue. */
export function SwiftArchive({ api, account }: { api: LegacyArchiveData; account: string }) {
  const { lang, t } = useLanguage();
  const [archives, setArchives] = useState<LegacyArchiveSummary[]>([]);
  const [review, setReview] = useState<LegacyArchiveReview>();
  const [current, setCurrent] = useState<LegacyArchiveSummary>();
  const [page, setPage] = useState<Page>();
  const [item, setItem] = useState<LegacyArchiveItem>();
  const [query, setQuery] = useState("");
  const [searched, setSearched] = useState("");
  const [notice, setNotice] = useState<"saved" | "imported" | "present" | "failed">();
  const [busy, setBusy] = useState(true);
  const generation = useRef(0);
  const pending = useRef<string | null>(null);
  const discard = (id: string) => api.discard(id).catch(() => {});
  useEffect(() => {
    const epoch = ++generation.current;
    void api.list().then(result => {
      if (generation.current === epoch) setArchives(result);
    }, () => {
      if (generation.current === epoch) setNotice("failed");
    }).finally(() => { if (generation.current === epoch) setBusy(false); });
    return () => {
      ++generation.current;
      if (pending.current) void api.discard(pending.current).catch(() => {});
      pending.current = null;
    };
  }, [api]);

  async function run<T>(request: () => Promise<T>, apply: (value: T) => void, stale?: (value: T) => void) {
    if (busy) return;
    const epoch = generation.current;
    setBusy(true); setNotice(undefined);
    try {
      const result = await request();
      if (generation.current === epoch) apply(result); else stale?.(result);
    } catch {
      if (generation.current === epoch) setNotice("failed");
    } finally {
      if (generation.current === epoch) setBusy(false);
    }
  }
  const pick = () => run(api.inspect, value => {
    if (value) { pending.current = value.reviewId; setReview(value); }
  }, value => { if (value) void discard(value.reviewId); });
  function cancel() {
    if (pending.current) void discard(pending.current);
    pending.current = null;
    setReview(undefined); setNotice(undefined);
  }
  function approve(value: LegacyArchiveReview) {
    const id = value.reviewId;
    pending.current = null;
    setReview(undefined);
    void run(() => api.approve(id), result => {
      setArchives(before => [result.archive, ...before.filter(a => a.id !== result.archive.id)]);
      setNotice(result.alreadyImported ? "present" : "imported");
    });
  }
  function show(archive: LegacyArchiveSummary, q: string, offset?: number) {
    void run(() => api.search(archive.id, q, offset), result => {
      setCurrent(archive);
      setPage(offset && page ? { ...result, items: [...page.items, ...result.items] } : result);
      setQuery(q); setSearched(q);
    });
  }
  const saved = (result: "saved" | "cancelled") => { if (result === "saved") setNotice("saved"); };
  const when = (ms: number) => dateAndTime(new Date(ms).toISOString(), lang);
  const source = (value: LegacyArchiveSummary) => [value.account.name, value.account.email || value.account.id, when(value.createdAt)].join(t("actionsUi.separator"));
  const counts = (value: LegacyArchiveSummary) => t("archive.counts").replace("{items}", String(value.entryCount))
    .replace("{files}", String(value.fileCount)).replace("{size}", formatBytes(value.byteCount));
  return <section className="sa-section swift-archive" aria-label={t("archive.title")} aria-busy={busy}>
    <h3>{t("archive.title")}</h3>
    {notice && <p role={notice === "failed" ? "alert" : "status"} className={notice === "failed" ? "sa-error" : "sa-note"}>{t(`archive.${notice}`)}</p>}
    {review ? <>
      <p>{source(review)}</p>
      <p className="sa-note">{counts(review)}</p>
      <details><summary>{t("archive.dispositions")}</summary>
        <ul>{review.dispositions.map(d => <li key={d.collection}><strong>{d.collection}</strong> {t(`archive.${d.mode}`)}<small>{d.reason}</small></li>)}</ul>
      </details>
      <p>{t("archive.destination").replace("{account}", account)}</p>
      <div className="sa-actions">
        <button type="button" className="button" disabled={busy} onClick={cancel}>{t("cancel")}</button>
        <button type="button" className="button primary" disabled={busy} onClick={() => approve(review)}>{t("archive.approve")}</button>
      </div>
    </> : current ? <>
      <div className="sa-actions">
        <button type="button" className="button" disabled={busy} onClick={() => {
          setNotice(undefined);
          if (item) setItem(undefined); else { setCurrent(undefined); setPage(undefined); }
        }}>{t("back")}</button>
        <button type="button" className="button" disabled={busy} onClick={() => void run(() => api.exportOriginal(current.id), saved)}>{t("archive.export")}</button>
      </div>
      <p className="sa-note">{source(current)}</p>
      {item ? <>
        <h3>{item.title}</h3>
        <small>{when(item.createdAt)}</small>
        <div className="archive-body">{item.text}</div>
        {item.audio.map(file => <button key={file.id} type="button" className="button" disabled={busy}
          onClick={() => void run(() => api.saveAudio(current.id, item.id, file.id), saved)}>
          {[t("archive.audio"), file.name, formatBytes(file.size)].join(t("actionsUi.separator"))}
        </button>)}
      </> : <>
        <form className="sa-actions" onSubmit={e => { e.preventDefault(); show(current, query.trim()); }}>
          <input type="search" className="sa-input" aria-label={t("archive.search")} placeholder={t("archive.search")}
            value={query} disabled={busy} onChange={e => setQuery(e.currentTarget.value)} />
          <button type="submit" className="button" disabled={busy}>{t("saSearch")}</button>
        </form>
        {page && !page.items.length && <p role="status" className="sa-note">{t("archive.empty")}</p>}
        {page?.items.map(row => <button type="button" className="archive-row" key={row.id} disabled={busy}
          onClick={() => void run(() => api.read(current.id, row.id), setItem)}>
          <span>{row.title}</span><small>{[t(`archive.${row.kind}`), when(row.createdAt)].join(t("actionsUi.separator"))}</small>
        </button>)}
        {page && page.nextOffset !== null && <button type="button" className="button" disabled={busy}
          onClick={() => show(current, searched, page.nextOffset ?? undefined)}>{t("archive.more")}</button>}
      </>}
    </> : <>
      <p className="sa-note">{t("archive.help")}</p>
      <div className="sa-actions"><button type="button" className="button" disabled={busy} onClick={() => void pick()}>{t("archive.pick")}</button></div>
      {archives.map(archive => <button type="button" className="archive-row" key={archive.id} disabled={busy}
        onClick={() => show(archive, "")}><span>{source(archive)}</span><small>{counts(archive)}</small></button>)}
    </>}
  </section>;
}
