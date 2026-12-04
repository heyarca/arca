import { useCallback, useEffect, useState } from "react";
import type { LocalMeeting, MeetingSharing, ShareApproval, ShareDelivery, ShareSettings, ShareState, SlackTargets } from "../data/localMeetings";
import type { Language, StringKey, Translate } from "../strings/catalog";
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

// This card's newer words. en.json and ko.json are being edited by several slices at once, so these
// live here like connectCopy.ts; `satisfies` keeps both languages complete. Fold in when quiet.
const en = {
  needsCheck: "Needs checking",
  resend: "Send again (may duplicate)",
  resendWarning: "These may already have arrived. Sending again can make a duplicate.",
  resendConfirm: "Send again anyway",
  cancel: "Cancel",
  suggested: "Invited to {title} on your calendar",
  addSuggested: "Add {email}",
  elsewhere: "Already sent from another device.",
};
const ko: typeof en = {
  needsCheck: "확인 필요",
  resend: "다시 보내기 (중복될 수 있어요)",
  resendWarning: "이미 도착했을 수도 있어요. 다시 보내면 같은 내용이 두 번 갈 수 있어요.",
  resendConfirm: "그래도 다시 보내기",
  cancel: "취소",
  suggested: "캘린더 일정 {title} 참석자",
  addSuggested: "{email} 추가",
  elsewhere: "다른 기기에서 이미 보냈어요.",
};
const copy = { en, ko } satisfies Record<Language, typeof en>;

/** The daemon's extra fields: a suggested event's attendees and a send claimed by another device. */
type CardState = ShareState & {
  suggestion?: { title: string; emails: string[] } | null;
  elsewhere?: { sharedAt: string; sharedTo: string | null } | null;
};
type Approval = ShareApproval & { resendUnknown?: true };

const pending = (d: ShareDelivery) => d.startedAt !== null && d.sentAt === null && d.error === null;
/** It may have gone out (cut off, timed out): never sent again without an explicit confirm. */
const unknown = (d: ShareDelivery) => d.error === "unknown" || d.error === "interrupted";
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
  const words = copy[lang];
  const notes = meeting.notes;
  const [state, setState] = useState<CardState>();
  const [loadFailed, setLoadFailed] = useState(false);
  const [summary, setSummary] = useState(() => (notes ? shareSummary(notes, t) : ""));
  const [recipients, setRecipients] = useState<string[]>([]);
  const [draft, setDraft] = useState("");
  const [slack, setSlack] = useState<string | null>(null);
  const [targets, setTargets] = useState<SlackTargets>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const read = useCallback(async () => {
    try {
      const next: CardState = await api.state(meeting.id);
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
  if (state.elsewhere && !shared) {
    return (
      <section className="swiftLib-card meeting-share" aria-labelledby="meeting-share-title">
        <h3 id="meeting-share-title" className="swiftLib-cardHeading">{t("meetingShareTitle")}</h3>
        <p role="status" className="meeting-share-done">{words.elsewhere}</p>
        {state.elsewhere.sharedTo && <p className="meeting-share-hint">{state.elsewhere.sharedTo}</p>}
      </section>
    );
  }
  if (!state.gmail && !state.slack && !shared) {
    return <section className="swiftLib-card meeting-share"><p className="meeting-share-hint">{t("meetingShareConnect")}</p></section>;
  }

  function add(raw: string) {
    const parts = raw.split(/[\s,;]+/).map((p) => p.trim()).filter(Boolean);
    const valid = parts.filter((p) => emailPattern.test(p));
    setRecipients((list) => [...list, ...valid.filter((p) => !list.some((r) => r.toLowerCase() === p.toLowerCase()))]);
    setDraft(parts.filter((p) => !emailPattern.test(p)).join(" "));
  }
  async function approve(list: string[], channel: string | null, send: boolean, resendUnknown = false) {
    if (!notes) return;
    setBusy(true); setFailed(false); setConfirming(false);
    const body: Approval = {
      subject: shared?.subject || notes.title || t("meetingUntitled"),
      summary: shared?.summary || summary, recipients: list, slackChannel: channel, send,
      ...(resendUnknown ? { resendUnknown: true as const } : {}),
    };
    try {
      const next = await api.approve(meeting.id, body);
      setState((previous) => previous && { ...previous, shared: next });
    } catch {
      setFailed(true);
      // The daemon may have sent some before failing: show what it recorded.
      await read();
    } finally { setBusy(false); }
  }
  function resend(list: ShareDelivery[], resendUnknown: boolean) {
    if (!shared) return;
    const channel = shared.slack && list.includes(shared.slack) ? shared.slack.to : null;
    void approve(list.filter((d) => d !== shared.slack).map((d) => d.to), channel, true, resendUnknown);
  }

  const sent = deliveries.filter((d) => d.sentAt !== null);
  const unconfirmed = deliveries.filter(unknown);
  const broken = deliveries.filter((d) => d.error !== null && !unknown(d));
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
            <li key={(d === shared.slack ? "slack:" : "") + d.to}
              data-state={d.sentAt ? "sent" : unknown(d) ? "unknown" : d.error ? "failed" : "waiting"}>
              <span>{label(d)}</span>
              <small>{d.sentAt ? time(d.sentAt) : unknown(d) ? words.needsCheck
                : d.error ? t("meetingShareFailed").replace("{reason}", d.error) : pending(d) ? t("meetingShareSending") : ""}</small>
            </li>
          ))}
        </ul>
        {!sending && (broken.length > 0 || unsent.length > 0) && (
          <button type="button" className="button" disabled={busy} onClick={() => resend([...broken, ...unsent], false)}>
            {t(broken.length ? "meetingShareRetry" : "meetingShareSendNow")}
          </button>
        )}
        {!sending && unconfirmed.length > 0 && (
          <div className="meeting-share-unknown">
            <p>{t("meetingShareUnconfirmed")}</p>
            {confirming ? (
              <div role="group" aria-label={words.resend}>
                <p role="alert">{words.resendWarning}</p>
                <button type="button" className="button" disabled={busy} onClick={() => resend(unconfirmed, true)}>{words.resendConfirm}</button>
                <button type="button" className="button" onClick={() => setConfirming(false)}>{words.cancel}</button>
              </div>
            ) : (
              <button type="button" className="button" disabled={busy} onClick={() => setConfirming(true)}>{words.resend}</button>
            )}
          </div>
        )}
        {failed && <p role="alert">{t("meetingShareError")}</p>}
      </section>
    );
  }

  const ready = (state.gmail && recipients.length > 0) || (state.slack && slack !== null);
  const suggestion = state.suggestion;
  const suggested = suggestion?.emails.filter((e) => !recipients.some((r) => r.toLowerCase() === e.toLowerCase())) ?? [];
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
          {suggestion && suggested.length > 0 && (
            <div className="meeting-share-suggested">
              <span id="meeting-share-suggested">{words.suggested.replace("{title}", suggestion.title)}</span>
              <ul className="meeting-share-chips" aria-labelledby="meeting-share-suggested">
                {suggested.map((e) => (
                  <li key={e}>
                    <button type="button" aria-label={words.addSuggested.replace("{email}", e)} onClick={() => setRecipients((list) => [...list, e])}><Icon name="plus" />{e}</button>
                  </li>
                ))}
              </ul>
            </div>
          )}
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
  async function adopt() {
    setFailed(false);
    try { await api.adopt?.(); setValue(await api.settings()); } catch { setFailed(true); }
  }
  if (!value) return failed ? <p role="alert">{t("meetingLoadError")}</p> : null;
  return (
    <div className="meeting-setting meeting-share-settings">
      {value.adoptableConnections?.length ? <section aria-labelledby="meeting-share-adopt">
        <h4 id="meeting-share-adopt" className="sr-only">{t("meetingShareAdoptPrompt")}</h4>
        <p>{t("meetingShareAdoptPrompt")}</p>
        <small>{new Intl.ListFormat(undefined, { type: "conjunction" }).format(value.adoptableConnections)}</small>
        <button type="button" onClick={() => void adopt()}>{t("meetingShareAdopt")}</button>
      </section> : null}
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
