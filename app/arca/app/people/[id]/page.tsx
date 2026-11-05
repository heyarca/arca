"use client";

import Link from "next/link";
import { useParams, useRouter } from "next/navigation";
import { useCallback, useEffect, useState } from "react";

import { api, STATUS_KO } from "../../client";
import {
  consentLabel,
  fmtDate,
  fmtDateTime,
  fmtPhone,
  VIA_KO,
  type CommitmentLite,
  type HeardOf,
  type PersonDetail,
} from "../types";

// "What do I know about X" — profile, every place you met, contacts, what
// ARCA remembers, and promises both ways (docs/ARCA-PEOPLE.md DoD #5).
export default function PersonPage() {
  const { id } = useParams<{ id: string }>();
  const router = useRouter();
  const [d, setD] = useState<PersonDetail | null>(null);
  const [heardOf, setHeardOf] = useState<HeardOf[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState(false);

  const load = useCallback(async () => {
    try {
      const [detail, list] = await Promise.all([
        api<PersonDetail>(`/api/brain/people/${id}`),
        api<{ heardOf: HeardOf[] }>(`/api/brain/people`),
      ]);
      // Cleared only once the data is back, so no state is set synchronously
      // inside the effect that calls this.
      setError(null);
      // A merged id resolves to the survivor; put the survivor in the URL.
      if (detail.person.id !== id) router.replace(`/arca/app/people/${detail.person.id}`);
      setD(detail);
      setHeardOf(list.heardOf);
    } catch (e) {
      setError(e instanceof Error ? e.message : "불러오지 못했습니다.");
    }
  }, [id, router]);

  useEffect(() => {
    // Deferred a tick, as the list page does, so the effect itself sets no state.
    const t = setTimeout(() => void load(), 0);
    return () => clearTimeout(t);
  }, [load]);

  async function act(fn: () => Promise<unknown>) {
    setBusy(true);
    try {
      await fn();
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : "처리하지 못했습니다.");
    } finally {
      setBusy(false);
    }
  }

  if (error && !d) {
    return (
      <div className="app-empty">
        <h2>불러오지 못했습니다</h2>
        <p>{error}</p>
        <Link className="a-btn-ghost" href="/arca/app/people">
          사람 목록으로
        </Link>
      </div>
    );
  }
  if (!d) return <div className="app-loading">불러오는 중</div>;

  const p = d.person;
  const contacts: Array<[string, string, string | null]> = [
    ...p.emails.map((e): [string, string, string | null] => ["이메일", e, `mailto:${e}`]),
    ...p.phones.map((n): [string, string, string | null] => ["전화", fmtPhone(n), `tel:+${n}`]),
    ...p.links.map((l): [string, string, string | null] => ["링크", l.replace(/^https?:\/\//, ""), l]),
    ...Object.entries(p.socials ?? {})
      .filter(([k]) => k !== "email" && k !== "phone")
      .map(([k, v]): [string, string, string | null] => [k, v.replace(/^https?:\/\//, ""), v.startsWith("https://") ? v : null]),
  ];
  const handle = d.identities.find((i) => i.kind === "handle")?.value;

  return (
    <>
      <div className="app-head">
        <div>
          <Link href="/arca/app/people" style={{ textDecoration: "none", fontSize: 14, color: "var(--ter)" }}>
            ← 사람
          </Link>
          <h1 style={{ marginTop: 10 }}>{p.name}</h1>
          <p>
            {[p.role, p.company].filter(Boolean).join(" · ") || "소속 미상"}
            {handle ? ` · ring.heyarca.app/c/${handle}` : ""}
          </p>
        </div>
        <button className="a-btn-ghost" onClick={() => setEditing((v) => !v)} disabled={busy}>
          {editing ? "닫기" : "고치기"}
        </button>
      </div>

      {error && <p className="hint" style={{ color: "var(--accent)" }}>{error}</p>}
      {editing && <EditForm d={d} busy={busy} onSave={(patch) => act(() => api(`/api/brain/people/${p.id}`, { method: "PATCH", body: JSON.stringify(patch) }).then(() => setEditing(false)))} />}

      <div className="app-grid">
        <div>
          <section className="person-section">
            <h3 className="person-h">ARCA가 기억하는 것</h3>
            {d.page ? (
              <div className="app-panel">
                <p style={{ margin: "0 0 12px", fontWeight: 700 }}>{d.page.summary}</p>
                <div className="person-body">{d.page.body}</div>
                <p className="hint" style={{ marginTop: 12 }}>
                  {d.page.slug} · {fmtDate(d.page.updatedAt)} 정리
                </p>
              </div>
            ) : (
              <p className="hint">아직 정리된 페이지가 없어요. 대화가 쌓이면 다음 기억 정리 때 생깁니다.</p>
            )}
            {d.entries.length > 0 && (
              <ul className="log person-entries">
                {d.entries.map((e) => (
                  <li key={e.id}>
                    {e.text} <span className="hint">· {fmtDate(e.createdAt)}</span>
                  </li>
                ))}
              </ul>
            )}
          </section>

          <section className="person-section">
            <h3 className="person-h">만난 기록</h3>
            {d.encounters.length === 0 ? (
              <p className="hint">만난 기록이 없어요.</p>
            ) : (
              <ol className="person-timeline">
                {d.encounters.map((e) => (
                  <li key={e.id}>
                    <div className="when">{fmtDateTime(e.at)}</div>
                    <div>
                      <b>{e.place ?? "장소 미상"}</b>
                      <span className="hint"> · {VIA_KO[e.via] ?? e.via}</span>
                      {e.lat !== null && e.lng !== null && (
                        <span className="hint">
                          {" · "}
                          <a href={`https://maps.google.com/?q=${e.lat},${e.lng}`} target="_blank" rel="noreferrer" style={{ color: "inherit" }}>
                            지도
                          </a>
                        </span>
                      )}
                      {e.note && <div className="hint">{e.note}</div>}
                    </div>
                  </li>
                ))}
              </ol>
            )}
          </section>

          <CommitmentList title="내가 한 약속 · 진행 중" items={d.commitments.open} />
          <CommitmentList title="감지된 약속" items={d.commitments.proposed} />
          <CommitmentList title="닫힌 약속" items={d.commitments.closed} />
        </div>

        <aside>
          <div className="app-panel">
            <h3>연락처</h3>
            {contacts.length === 0 && <p className="hint">연락처가 없어요. 같은 사람인지 확인할 방법이 없으니 고치기에서 추가해 주세요.</p>}
            {contacts.map(([label, text, href]) => (
              <div className="src-row" key={`${label}:${text}`}>
                <span className="hint">{label}</span>
                {href ? (
                  <a href={href} target={href.startsWith("http") ? "_blank" : undefined} rel="noreferrer" style={{ color: "inherit" }}>
                    {text}
                  </a>
                ) : (
                  <span>{text}</span>
                )}
              </div>
            ))}
          </div>

          <div className="app-panel">
            <h3>대화 기억 동의</h3>
            <p style={{ margin: 0, fontWeight: 700 }}>{consentLabel(p.recordingConsent)}</p>
            <p className="hint" style={{ marginTop: 8 }}>
              가장 최근에 만났을 때 받은 답을 따릅니다. “기억하지 말아요”면 대화 내용은 저장하지 않고, 만난 기록과 연락처만 남깁니다.
            </p>
          </div>

          <div className="app-panel">
            <h3>요약</h3>
            <div className="src-row">
              <span className="hint">처음 만남</span>
              <span>{fmtDate(p.firstMetAt)}</span>
            </div>
            <div className="src-row">
              <span className="hint">최근 만남</span>
              <span>{fmtDate(p.lastMetAt)}</span>
            </div>
            <div className="src-row">
              <span className="hint">만난 횟수</span>
              <span>{p.encounterCount}</span>
            </div>
          </div>

          {d.suggestions.length > 0 && (
            <div className="app-panel">
              <h3>같은 사람일 수도</h3>
              {d.suggestions.map((s) => (
                <div className="src-row" key={s.personId}>
                  <Link href={`/arca/app/people/${s.personId}`} style={{ color: "inherit" }}>
                    {s.name}
                    {s.company ? <span className="hint"> · {s.company}</span> : null}
                  </Link>
                  <button
                    className="a-btn-ghost person-mini"
                    disabled={busy}
                    onClick={() => {
                      if (!confirm(`${s.name}을(를) ${p.name}에 합칠까요? 만난 기록·연락처·기억이 모두 옮겨집니다.`)) return;
                      void act(() => api(`/api/brain/people/merge`, { method: "POST", body: JSON.stringify({ winner: p.id, loser: s.personId }) }));
                    }}
                  >
                    합치기
                  </button>
                </div>
              ))}
            </div>
          )}

          {heardOf.length > 0 && (
            <div className="app-panel">
              <h3>이 사람이에요</h3>
              <p className="hint" style={{ marginTop: 0 }}>
                대화에서 이름만 나온 페이지 중 이 사람인 것을 연결하면, 그 기억이 이 사람에게 합쳐집니다.
              </p>
              {heardOf.map((h) => (
                <div className="src-row" key={h.slug}>
                  <span>
                    {h.title}
                    <span className="hint"> · {h.slug}</span>
                  </span>
                  <button
                    className="a-btn-ghost person-mini"
                    disabled={busy}
                    onClick={() => void act(() => api(`/api/brain/people/${p.id}/bind-page`, { method: "POST", body: JSON.stringify({ slug: h.slug }) }))}
                  >
                    연결
                  </button>
                </div>
              ))}
            </div>
          )}
        </aside>
      </div>
    </>
  );
}

function CommitmentList({ title, items }: { title: string; items: CommitmentLite[] }) {
  if (items.length === 0) return null;
  return (
    <section className="person-section">
      <h3 className="person-h">{title}</h3>
      <div className="c-list">
        {items.map((c) => (
          <Link key={c.id} className="c-card" href={`/arca/app/c/${c.id}`}>
            <div className="c-top">
              <span className={`status ${c.status}`}>{STATUS_KO[c.status] ?? c.status}</span>
              <span>{c.due ?? "기한 미정"}</span>
            </div>
            <h4>{c.title}</h4>
          </Link>
        ))}
      </div>
    </section>
  );
}

type Patch = { name: string; company: string | null; role: string | null; emails: string[]; phones: string[]; links: string[] };

function EditForm({ d, busy, onSave }: { d: PersonDetail; busy: boolean; onSave: (patch: Patch) => void }) {
  const p = d.person;
  const [name, setName] = useState(p.name);
  const [company, setCompany] = useState(p.company ?? "");
  const [role, setRole] = useState(p.role ?? "");
  const [emails, setEmails] = useState(p.emails.join("\n"));
  const [phones, setPhones] = useState(p.phones.map(fmtPhone).join("\n"));
  const [links, setLinks] = useState(p.links.join("\n"));
  const lines = (s: string) => s.split(/[\n,]/).map((x) => x.trim()).filter(Boolean);
  return (
    <form
      className="app-panel person-edit"
      onSubmit={(e) => {
        e.preventDefault();
        onSave({ name, company: company || null, role: role || null, emails: lines(emails), phones: lines(phones), links: lines(links) });
      }}
    >
      <h3>고치기</h3>
      <label>
        이름
        <input className="field" value={name} onChange={(e) => setName(e.target.value)} required maxLength={120} />
      </label>
      <div className="row">
        <label>
          회사
          <input className="field" value={company} onChange={(e) => setCompany(e.target.value)} maxLength={120} />
        </label>
        <label>
          역할
          <input className="field" value={role} onChange={(e) => setRole(e.target.value)} maxLength={120} />
        </label>
      </div>
      <label>
        이메일 (한 줄에 하나)
        <textarea className="field" rows={2} value={emails} onChange={(e) => setEmails(e.target.value)} />
      </label>
      <label>
        전화 (한 줄에 하나)
        <textarea className="field" rows={2} value={phones} onChange={(e) => setPhones(e.target.value)} />
      </label>
      <label>
        링크 (한 줄에 하나)
        <textarea className="field" rows={2} value={links} onChange={(e) => setLinks(e.target.value)} />
      </label>
      <p className="hint">이름을 바꿔도 페이지 주소({p.slug})는 그대로라 다른 기억의 링크가 깨지지 않습니다.</p>
      <button className="a-btn" type="submit" disabled={busy}>
        저장
      </button>
    </form>
  );
}
