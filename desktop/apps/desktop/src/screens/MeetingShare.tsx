import { useCallback, useEffect, useState } from "react";
import type { LocalMeeting, MeetingSharing, ShareDelivery, ShareSettings, ShareState, SlackTargets } from "../data/localMeetings";
import type { StringKey, Translate } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Icon } from "../components/Icon";
import "../styles/meeting-share.css";

/** The text that goes out, built from the notes; the user edits it before approving. */
export function shareSummary(notes: NonNullable<LocalMeeting["notes"]>, t: Translate) {
  const parts = [notes.tldr.trim()];
  if (notes.decisions.length) parts.push(`## ${t("decisions")}\n` + notes.decisions.map((d) => `- ${d}`).join("\n"));
  if (notes.promises.length) {
    parts.push(`## ${t("meetingPromises")}\n` + notes.promises
      .map((p) => `- ${[p.who, p.what, p.due].filter(Boolean).join(" · ")}`).join("\n"));
  }
  return parts.filter(Boolean).join("\n\n");
}

const pending = (d: ShareDelivery) => d.startedAt !== null && d.sentAt === null && d.error === null;
const emailPattern = /^[^\s@<>,;:"()[\]\\]+@[^\s@<>,;:"()[\]\\]+\.[^\s@<>,;:"()[\]\\]+$/;

function SlackPicker({ targets, value, onChange, label, none }: {
  targets: SlackTargets; value: string | null; onChange: (value: string | null) => void; label: StringKey; none: StringKey;
}) {
  const { t } = useLanguage();
  return (
    <label className="meeting-share-field">{t(label)}
      <select value={value ?? ""} onChange={(e) => onChange(e.currentTarget.value || null)}>
        <option value="">{t(none)}</option>
        {targets.me && <option value={targets.me}>{t("meetingShareSlackMe")}</option>}
        {targets.channels.map((c) => <option key={c.id} value={c.id}>{"#" + c.name}</option>)}
        {value && value !== targets.me && !targets.channels.some((c) => c.id === value) && <option value={value}>{value}</option>}
      </select>
    </label>
  );
}

export function MeetingShareCard({ api, meeting }: { api: MeetingSharing; meeting: LocalMeeting }) {
  const { t, lang } = useLanguage();
  const notes = meeting.notes;
  const [state, setState] = useState<ShareState>();
  const [loadFailed, setLoadFailed] = useState(false);
  const [summary, setSummary] = useState(() => (notes ? shareSummary(notes, t) : ""));
  const [recipients, setRecipients] = useState<string[]>([]);
  const [draft, setDraft] = useState("");
  const [slack, setSlack] = useState<string | null>(null);
  const [targets, setTargets] = useState<SlackTargets>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const read = useCallback(async () => {
    try {
      const next = await api.state(meeting.id);
      setState(next);
      setLoadFailed(false);
      return next;
    } catch { setLoadFailed(true); return undefined; }
  }, [api, meeting.id]);
  useEffect(() => {
    let active = true;
    void read().then((next) => {
      if (!active || !next) return;
      setRecipients(next.recipients);
      setSlack(next.slackChannel);
      if (next.slack) api.slack().then((value) => { if (active) setTargets(value); }, () => {});
    });
    return () => { active = false; };
  }, [api, read]);
  const shared = state?.shared ?? null;
  const deliveries = shared ? [...shared.emails, ...(shared.slack ? [shared.slack] : [])] : [];
  const sending = deliveries.some(pending);
  useEffect(() => {
    if (!sending || busy) return;
    const timer = setTimeout(() => void read(), 1500);
    return () => clearTimeout(timer);
  }, [sending, busy, read, state]);
  if (!notes) return null;
  if (!state) return loadFailed ? <section className="swiftLib-card meeting-share"><p role="alert">{t("meetingLoadError")}</p></section> : null;
  if (!state.gmail && !state.slack && !shared) {
    return <section className="swiftLib-card meeting-share"><p className="meeting-share-hint">{t("meetingShareConnect")}</p></section>;
  }

  function add(raw: string) {
    const parts = raw.split(/[\s,;]+/).map((p) => p.trim()).filter(Boolean);
    const valid = parts.filter((p) => emailPattern.test(p));
    setRecipients((list) => [...list, ...valid.filter((p) => !list.some((r) => r.toLowerCase() === p.toLowerCase()))]);
    setDraft(parts.filter((p) => !emailPattern.test(p)).join(" "));
  }
  async function approve(list: string[], channel: string | null, send: boolean) {
    if (!notes) return;
    setBusy(true); setFailed(false);
    try {
      const next = await api.approve(meeting.id, {
        subject: shared?.subject || notes.title || t("meetingUntitled"),
        summary: shared?.summary || summary, recipients: list, slackChannel: channel, send,
      });
      setState((previous) => previous && { ...previous, shared: next });
    } catch { setFailed(true); } finally { setBusy(false); }
  }

  const sent = deliveries.filter((d) => d.sentAt !== null);
  const broken = deliveries.filter((d) => d.error !== null);
  const unsent = deliveries.filter((d) => d.sentAt === null && d.startedAt === null && d.error === null);
  const time = (ms: number) => new Intl.DateTimeFormat(lang, { hour: "numeric", minute: "2-digit" }).format(new Date(ms));
  const label = (d: ShareDelivery) => d === shared?.slack
    ? (d.to === targets?.me ? t("meetingShareSlackMe") : "#" + (targets?.channels.find((c) => c.id === d.to)?.name ?? d.to))
    : d.to;

  if (shared) {
    const last = Math.max(0, ...sent.map((d) => d.sentAt ?? 0));
    return (
      <section className="swiftLib-card meeting-share" aria-labelledby="meeting-share-title">
        <h3 id="meeting-share-title" className="swiftLib-cardHeading">{t("meetingShareTitle")}</h3>
        {sent.length > 0 && (
          <p role="status" className="meeting-share-done">
            {t("meetingShareSent").replace("{count}", String(sent.length)).replace("{time}", time(last))}
          </p>
        )}
        {sending && <p role="status">{t("meetingShareSending")}</p>}
        {!sending && unsent.length > 0 && sent.length === 0 && broken.length === 0 && <p>{t("meetingShareApproved")}</p>}
        <ul className="meeting-share-list">
          {deliveries.map((d) => (
            <li key={(d === shared.slack ? "slack:" : "") + d.to} data-state={d.sentAt ? "sent" : d.error ? "failed" : "waiting"}>
              <span>{label(d)}</span>
              <small>{d.sentAt ? time(d.sentAt) : d.error === "interrupted" ? t("meetingShareUnconfirmed")
                : d.error ? t("meetingShareFailed").replace("{reason}", d.error) : pending(d) ? t("meetingShareSending") : ""}</small>
            </li>
          ))}
        </ul>
        {!sending && (broken.length > 0 || unsent.length > 0) && (
          <button type="button" className="button" disabled={busy} onClick={() => {
            const retry = [...broken, ...unsent];
            const channel = shared.slack && retry.includes(shared.slack) ? shared.slack.to : null;
            void approve(retry.filter((d) => d !== shared.slack).map((d) => d.to), channel, true);
          }}>{t(broken.length ? "meetingShareRetry" : "meetingShareSendNow")}</button>
        )}
        {failed && <p role="alert">{t("meetingShareError")}</p>}
      </section>
    );
  }

  const ready = (state.gmail && recipients.length > 0) || (state.slack && slack !== null);
  return (
    <section className="swiftLib-card meeting-share" aria-labelledby="meeting-share-title">
      <h3 id="meeting-share-title" className="swiftLib-cardHeading">{t("meetingShareTitle")}</h3>
      <label className="meeting-share-field">{t("meetingShareSummary")}
        <textarea rows={8} value={summary} onChange={(e) => setSummary(e.currentTarget.value)} />
      </label>
      {state.gmail ? (
        <div className="meeting-share-field">
          <span id="meeting-share-to">{t("meetingShareTo")}</span>
          <ul className="meeting-share-chips" aria-labelledby="meeting-share-to">
            {recipients.map((r) => (
              <li key={r}>{r}
                <button type="button" aria-label={t("meetingShareRemove").replace("{email}", r)}
                  onClick={() => setRecipients((list) => list.filter((x) => x !== r))}><Icon name="close" /></button>
              </li>
            ))}
          </ul>
          <input type="email" value={draft} placeholder={t("meetingShareAdd")} aria-label={t("meetingShareAdd")}
            onChange={(e) => setDraft(e.currentTarget.value)} onBlur={() => draft && add(draft)}
            onKeyDown={(e) => { if (e.key === "Enter" || e.key === ",") { e.preventDefault(); add(draft); } }} />
        </div>
      ) : <p className="meeting-share-hint">{t("meetingShareConnectGmail")}</p>}
      {state.slack ? (targets
        ? <SlackPicker targets={targets} value={slack} onChange={setSlack} label="meetingShareSlack" none="meetingShareSlackNone" />
        : null) : <p className="meeting-share-hint">{t("meetingShareConnectSlack")}</p>}
      <button type="button" className="button primary" disabled={busy || !ready || !summary.trim()}
        onClick={() => void approve(state.gmail ? recipients : [], state.slack ? slack : null, state.autoSend)}>
        {t(busy ? "meetingShareSending" : state.autoSend ? "meetingShareApprove" : "meetingShareApproveOnly")}
      </button>
      {failed && <p role="alert">{t("meetingShareError")}</p>}
    </section>
  );
}

export function SharePreferences({ api }: { api: MeetingSharing }) {
  const { t } = useLanguage();
  const [value, setValue] = useState<ShareSettings>();
  const [targets, setTargets] = useState<SlackTargets>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let active = true;
    api.settings().then((v) => { if (active) setValue(v); }, () => { if (active) setFailed(true); });
    api.slack().then((v) => { if (active) setTargets(v); }, () => {});
    return () => { active = false; };
  }, [api]);
  async function save(next: ShareSettings) {
    setFailed(false);
    try { setValue(await api.setSettings(next)); } catch { setFailed(true); }
  }
  if (!value) return failed ? <p role="alert">{t("meetingLoadError")}</p> : null;
  return (
    <div className="meeting-setting meeting-share-settings">
      <label>
        <input type="checkbox" checked={value.autoSend} onChange={(e) => void save({ ...value, autoSend: e.currentTarget.checked })} />{" "}
        {t("meetingShareAuto")}
      </label>
      <label className="meeting-share-field">{t("meetingShareDefault")}
        <select value={value.recipients} onChange={(e) => void save({ ...value, recipients: e.currentTarget.value === "me" ? "me" : "attendees" })}>
          <option value="attendees">{t("meetingShareAttendees")}</option>
          <option value="me">{t("meetingShareJustMe")}</option>
        </select>
      </label>
      {targets?.connected
        ? <SlackPicker targets={targets} value={value.slackChannel} onChange={(slackChannel) => void save({ ...value, slackChannel })}
          label="meetingShareSlackDefault" none="meetingShareSlackNone" />
        : <small>{t("meetingShareConnectSlack")}</small>}
      {failed && <p role="alert">{t("meetingShareError")}</p>}
    </div>
  );
}
