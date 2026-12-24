"use client";

import { useEffect, useState } from "react";

/// The owner's beta desk. Applications arrive by email/Slack (there is no
/// database on this deployment); approving one means minting a signed
/// download link here and sending it. The admin token is kept in this
/// browser only.
export default function ArcaDash() {
  const [token, setToken] = useState("");
  const [email, setEmail] = useState("");
  const [days, setDays] = useState(14);
  const [link, setLink] = useState<string | null>(null);
  const [expires, setExpires] = useState<string | null>(null);
  const [invite, setInvite] = useState<string | null>(null);
  const [phase, setPhase] = useState<"idle" | "busy" | "error">("idle");
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const [dl, setDl] = useState<DownloadSummary | null>(null);
  const [dlError, setDlError] = useState("");

  async function loadDownloads() {
    setDlError("");
    window.localStorage.setItem("arcadash-token", token);
    try {
      const res = await fetch("/api/arca/beta/downloads", { headers: { Authorization: `Bearer ${token}` } });
      const data = await res.json();
      if (!res.ok || !data.ok) throw new Error(data.error ?? `HTTP ${res.status}`);
      setDl(data as DownloadSummary);
    } catch (err) {
      setDlError((err as Error).message);
    }
  }

  useEffect(() => {
    setToken(window.localStorage.getItem("arcadash-token") ?? "");
  }, []);

  async function mint(e: React.FormEvent) {
    e.preventDefault();
    setPhase("busy");
    setError("");
    setLink(null);
    window.localStorage.setItem("arcadash-token", token);
    try {
      const res = await fetch("/api/arca/beta/link", {
        method: "POST",
        headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` },
        body: JSON.stringify({ email, days }),
      });
      const data = await res.json();
      if (!res.ok || !data.ok) throw new Error(data.error ?? `HTTP ${res.status}`);
      setLink(data.link);
      setExpires(data.expiresAt);
      setInvite(data.invite ?? null);
      setPhase("idle");
    } catch (err) {
      setError((err as Error).message);
      setPhase("error");
    }
  }

  const mailto = link
    ? `mailto:${email}?subject=${encodeURIComponent("ARCA 베타 다운로드 링크")}&body=${encodeURIComponent(
        `안녕하세요! ARCA macOS 베타 링크입니다 (14일 유효).\n\n${link}\n\n설치: 다운로드한 파일을 열어 ARCA Beta를 응용 프로그램 폴더로 옮기고 실행하세요.\n\n초대 코드 (온보딩 "Brain" 단계에 붙여 넣으면 API 키 없이 바로 쓸 수 있어요, 90일 유효):\n${invite ?? ""}\n\niPhone은 TestFlight: https://testflight.apple.com/join/U78MNCxj\n\n— 박민성`
      )}`
    : "";

  return (
    <main style={{ fontFamily: "-apple-system, Pretendard, sans-serif", background: "#0b0d14", color: "#f4f1ea", minHeight: "100vh", padding: "56px 20px" }}>
      <div style={{ maxWidth: 640, margin: "0 auto", display: "grid", gap: 20 }}>
        <div>
          <p style={{ letterSpacing: 3, fontSize: 11, fontWeight: 800, color: "#ff6000", margin: 0 }}>ARCA DASH</p>
          <h1 style={{ fontSize: 30, margin: "6px 0 4px" }}>베타 승인</h1>
          <p style={{ opacity: 0.6, margin: 0, lineHeight: 1.6 }}>
            신청은 메일·슬랙으로 도착합니다. 여기서 이메일을 넣으면 그 사람 전용 다운로드 링크(HMAC 서명, 기본 14일)가 만들어져요.
            서명 비밀키를 바꾸면 모든 링크가 한 번에 무효화됩니다.
          </p>
        </div>

        <form onSubmit={mint} style={{ display: "grid", gap: 10, background: "rgba(255,255,255,0.05)", padding: 18, borderRadius: 16 }}>
          <label style={{ fontSize: 12, opacity: 0.6 }}>관리자 토큰 (이 브라우저에만 저장)</label>
          <input type="password" value={token} onChange={(e) => setToken(e.target.value)} placeholder="ARCA_ADMIN_TOKEN" required style={inputStyle} />
          <label style={{ fontSize: 12, opacity: 0.6 }}>신청자 이메일</label>
          <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} placeholder="tester@example.com" required style={inputStyle} />
          <label style={{ fontSize: 12, opacity: 0.6 }}>유효 기간 (일)</label>
          <input type="number" min={1} max={90} value={days} onChange={(e) => setDays(Number(e.target.value))} style={{ ...inputStyle, width: 120 }} />
          <button type="submit" disabled={phase === "busy"} style={btnStyle}>
            {phase === "busy" ? "…" : "다운로드 링크 만들기"}
          </button>
          {error && <p style={{ color: "#ffb36b", margin: 0 }}>{error}</p>}
        </form>

        {link && (
          <div style={{ display: "grid", gap: 10, background: "rgba(82,219,115,0.08)", border: "1px solid rgba(82,219,115,0.35)", padding: 18, borderRadius: 16 }}>
            <p style={{ margin: 0, fontWeight: 700 }}>승인 링크 · {expires ? new Date(expires).toLocaleDateString("ko-KR") : ""}까지</p>
            <code style={{ wordBreak: "break-all", fontSize: 12, opacity: 0.85 }}>{link}</code>
            {invite && (
              <>
                <p style={{ margin: "6px 0 0", fontWeight: 700 }}>초대 코드 (키 없이 ARCA Cloud 사용, 90일)</p>
                <code style={{ wordBreak: "break-all", fontSize: 12, opacity: 0.85 }}>{invite}</code>
              </>
            )}
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              <button
                type="button"
                style={btnStyle}
                onClick={async () => {
                  await navigator.clipboard.writeText(link);
                  setCopied(true);
                  setTimeout(() => setCopied(false), 1500);
                }}
              >
                {copied ? "복사했어요" : "링크 복사"}
              </button>
              <a href={mailto} style={{ ...btnStyle, background: "rgba(255,255,255,0.1)", color: "#fff", textDecoration: "none" }}>
                메일 초안 열기
              </a>
            </div>
          </div>
        )}

        <div style={{ display: "grid", gap: 10, background: "rgba(255,255,255,0.05)", padding: 18, borderRadius: 16 }}>
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
            <h2 style={{ fontSize: 18, margin: 0 }}>다운로드 기록</h2>
            <button type="button" onClick={loadDownloads} disabled={!token} style={btnStyle}>불러오기</button>
          </div>
          <p style={{ opacity: 0.6, margin: 0, fontSize: 13, lineHeight: 1.6 }}>
            /download·랜딩·서명 링크의 모든 클릭이 <code>downloads</code> 테이블에 남습니다 (대상, 이메일(있으면), 국가/도시, 기기, 유입 경로).
          </p>
          {dlError && <p style={{ color: "#ffb36b", margin: 0 }}>{dlError}</p>}
          {dl && (
            <>
              <div style={{ display: "flex", gap: 14, flexWrap: "wrap", fontSize: 13 }}>
                <span>총 <b>{dl.total}</b></span>
                <span>고유 기기 <b>{dl.uniqueMachines}</b></span>
                <span>이메일 식별 <b>{dl.withEmail}</b></span>
                {Object.entries(dl.byTarget).map(([k, v]) => (
                  <span key={k}>{k} <b>{v}</b></span>
                ))}
              </div>
              <div style={{ overflowX: "auto" }}>
                <table style={{ width: "100%", fontSize: 12, borderCollapse: "collapse" }}>
                  <thead>
                    <tr style={{ opacity: 0.6, textAlign: "left" }}>
                      <th style={thStyle}>시각</th><th style={thStyle}>대상</th><th style={thStyle}>이메일</th><th style={thStyle}>위치</th><th style={thStyle}>유입</th><th style={thStyle}>기기</th>
                    </tr>
                  </thead>
                  <tbody>
                    {dl.recent.map((r, i) => (
                      <tr key={i} style={{ borderTop: "1px solid rgba(255,255,255,0.08)" }}>
                        <td style={tdStyle}>{new Date(r.at).toLocaleString("ko-KR", { timeZone: "Asia/Seoul" })}</td>
                        <td style={tdStyle}>{r.target}</td>
                        <td style={tdStyle}>{r.email ?? "—"}</td>
                        <td style={tdStyle}>{[r.city, r.country].filter(Boolean).join(", ") || "—"}</td>
                        <td style={tdStyle}>{r.source ?? "—"}</td>
                        <td style={{ ...tdStyle, maxWidth: 220, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }} title={r.userAgent ?? ""}>{shortUA(r.userAgent)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </div>

        <div style={{ opacity: 0.55, fontSize: 13, lineHeight: 1.7 }}>
          <p style={{ margin: 0 }}>공개 다운로드 페이지: /download (DMG · zip · TestFlight, 전부 추적 링크)</p>
          <p style={{ margin: 0 }}>iPhone/Watch는 승인 없이 TestFlight 공개 링크로: https://testflight.apple.com/join/U78MNCxj</p>
          <p style={{ margin: 0 }}>공식 Mac 빌드는 ARCA_MAC_DMG_URL / ARCA_MAC_ZIP_URL 또는 GitHub Releases latest의 ARCA-mac 파일에서 내려갑니다. 서명된 베타 초대 링크는 기존 베타 채널을 사용합니다.</p>
        </div>
      </div>
    </main>
  );
}

type DownloadSummary = {
  total: number;
  uniqueMachines: number;
  withEmail: number;
  byTarget: Record<string, number>;
  recent: Array<{ at: string; target: string; email: string | null; source: string | null; country: string | null; city: string | null; userAgent: string | null; referer: string | null }>;
};

function shortUA(ua: string | null): string {
  if (!ua) return "—";
  if (/iPhone/.test(ua)) return "iPhone";
  if (/iPad/.test(ua)) return "iPad";
  if (/Macintosh/.test(ua)) return /Safari/.test(ua) && !/Chrome/.test(ua) ? "Mac · Safari" : "Mac · " + (/Chrome/.test(ua) ? "Chrome" : "browser");
  if (/Windows/.test(ua)) return "Windows";
  if (/Android/.test(ua)) return "Android";
  return ua.slice(0, 40);
}

const thStyle: React.CSSProperties = { padding: "6px 8px", fontWeight: 600 };
const tdStyle: React.CSSProperties = { padding: "6px 8px", verticalAlign: "top" };

const inputStyle: React.CSSProperties = {
  background: "rgba(255,255,255,0.06)",
  border: "1px solid rgba(255,255,255,0.12)",
  color: "#fff",
  padding: "10px 12px",
  borderRadius: 10,
  fontSize: 14,
};
const btnStyle: React.CSSProperties = {
  background: "#ff6000",
  color: "#000",
  border: 0,
  padding: "10px 16px",
  borderRadius: 999,
  fontWeight: 800,
  cursor: "pointer",
};
