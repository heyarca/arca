"use client";

import Link from "next/link";
import { useCallback, useEffect, useRef, useState } from "react";

import { api } from "../client";
import { fmtDate, type HeardOf, type PeoplePage, type PersonSummary } from "./types";

// docs/ARCA-PEOPLE.md §6 step 5 — everyone you have met, where you last met
// them, and names ARCA heard in conversations but nobody has linked yet.
export default function PeoplePage() {
  const [people, setPeople] = useState<PersonSummary[] | null>(null);
  const [heardOf, setHeardOf] = useState<HeardOf[]>([]);
  const [nextOffset, setNextOffset] = useState<number | null>(null);
  const [q, setQ] = useState("");
  const [error, setError] = useState<string | null>(null);
  // Only the latest request may commit: a slow reply for "So" must not
  // overwrite the results already shown for "Sora".
  const latest = useRef(0);

  const load = useCallback(async (query: string, offset = 0) => {
    const ticket = ++latest.current;
    try {
      const params = new URLSearchParams();
      if (query) params.set("q", query);
      if (offset) params.set("offset", String(offset));
      const data = await api<PeoplePage>(`/api/brain/people${params.size ? `?${params}` : ""}`);
      if (ticket !== latest.current) return;
      setError(null);
      setPeople((prev) => (offset && prev ? [...prev, ...data.people] : data.people));
      setNextOffset(data.nextOffset);
      setHeardOf(data.heardOf);
    } catch (e) {
      if (ticket !== latest.current) return;
      setError(e instanceof Error ? e.message : "불러오지 못했습니다.");
      setPeople([]);
    }
  }, []);

  useEffect(() => {
    const t = setTimeout(() => void load(q.trim()), q ? 200 : 0);
    return () => clearTimeout(t);
  }, [q, load]);

  // A new query invalidates the old list's paging: "더 보기" with the old
  // offset would fetch the new query from the middle and append it to the
  // old results. It comes back with the new query's first page.
  function onQuery(next: string) {
    setQ(next);
    setNextOffset(null);
  }

  return (
    <>
      <div className="app-head">
        <div>
          <h1>
            만난 <span className="o">사람</span>
          </h1>
          <p>링을 탭하거나, 대화를 녹음하거나, 회의에서 화자를 지정하면 여기에 쌓입니다. 만난 장소와 연락처는 사람마다 한 곳에.</p>
        </div>
        <input
          className="field people-search"
          placeholder="이름, 회사, 이메일"
          value={q}
          onChange={(e) => onQuery(e.target.value)}
          aria-label="사람 검색"
        />
      </div>

      <div className="app-grid">
        <div>
          {people === null && !error && <div className="app-loading">사람을 불러오는 중</div>}
          {error && (
            <div className="app-empty">
              <h2>불러오지 못했습니다</h2>
              <p>{error}</p>
              <button className="a-btn-ghost" onClick={() => void load(q.trim())}>
                다시 시도
              </button>
            </div>
          )}
          {people && people.length === 0 && !error && (
            <div className="app-empty">
              <h2>{q ? "찾는 사람이 없어요" : "아직 만난 사람이 없어요"}</h2>
              <p>{q ? "다른 이름이나 이메일로 찾아보세요." : "ARCA Connect로 링을 탭하면 그 사람이 여기에 남습니다."}</p>
            </div>
          )}
          {people && people.length > 0 && (
            <div className="c-list">
              {people.map((p) => (
                <Link key={p.id} className="c-card person-card" href={`/arca/app/people/${p.id}`}>
                  <div className="c-top">
                    <span>{[p.role, p.company].filter(Boolean).join(" · ") || "소속 미상"}</span>
                    <span>{p.encounterCount > 0 ? `${p.encounterCount}번 만남` : "만남 기록 없음"}</span>
                  </div>
                  <h4>
                    {p.name}
                    {!p.verified && <span className="person-unverified">연락처 없음</span>}
                  </h4>
                  <div className="c-meta">
                    {p.lastMetAt ? `최근 ${fmtDate(p.lastMetAt)}${p.lastPlace ? ` · ${p.lastPlace}` : ""}` : "아직 만난 기록이 없어요"}
                  </div>
                </Link>
              ))}
            </div>
          )}
          {nextOffset !== null && (
            <button className="a-btn-ghost" style={{ marginTop: 16 }} onClick={() => void load(q.trim(), nextOffset)}>
              더 보기
            </button>
          )}
        </div>
        <aside>
          <div className="app-panel">
            <h3>들어봤지만 아직 안 만난 사람</h3>
            {heardOf.length === 0 ? (
              <p className="hint">대화에서 이름이 나왔지만 아직 연결되지 않은 사람이 여기에 보입니다.</p>
            ) : (
              heardOf.map((h) => (
                <div className="src-row" key={h.slug}>
                  <div>
                    <div style={{ fontWeight: 700 }}>{h.title}</div>
                    <div className="hint">{h.summary}</div>
                  </div>
                </div>
              ))
            )}
            {heardOf.length > 0 && (
              <p className="hint" style={{ marginTop: 12 }}>
                누군지 알면 그 사람 페이지에서 “이 사람이에요”로 연결하세요.
              </p>
            )}
          </div>
        </aside>
      </div>
    </>
  );
}
