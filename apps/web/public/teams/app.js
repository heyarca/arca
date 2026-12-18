/* Arca for Teams — one renderer for the desktop app (Electron, window.arca holds
   the device token in the main process) and the web fallback at /teams (session
   cookie). Copies live in heyarca/arca apps/web/public/teams/app.js and
   arca-teams renderer/app.js; keep them identical. Plain DOM, no build step. */

const DESKTOP = Boolean(window.arca);
const ASSET = DESKTOP ? "assets/" : "/teams/";
const WEB_VERSION = "0.2.3";
const root = document.getElementById("root");
const S = {
  boot: null,
  update: null,
  gate: { blocked: false },
  me: null,
  hint: null,
  profile: null,
  view: "home",
  entries: null,
  team: null, // { members, tasks, me }
  meetings: null, // desktop recordings (server meeting notes)
  openMeeting: null, // { kind: "rec" | "mem", id }
  editingEntry: null,
  editingTask: null,
  memoryShown: 30,
  rec: null,
  q: { memory: "", meetings: "" },
  boardFilter: "all",
  slack: null,
};

/* ---------- transport: desktop IPC or web fetch ---------- */

async function webFetch(method, path, body, form) {
  try {
    const res = await fetch(path, {
      method,
      credentials: "same-origin",
      headers: body ? { "content-type": "application/json" } : {},
      body: form || (body ? JSON.stringify(body) : undefined),
    });
    return { status: res.status, data: await res.json().catch(() => ({})) };
  } catch {
    return { status: 0, data: { error: "인터넷 연결을 확인해 주세요." } };
  }
}

const T = DESKTOP
  ? {
      boot: () => window.arca.boot(),
      api: (m, p, b) => window.arca.api(m, p, b),
      upload: async (p, fields, blob, name) => window.arca.upload(p, fields, await blob.arrayBuffer(), name, blob.type),
      signIn: () => window.arca.signIn(),
      cancelSignIn: () => window.arca.cancelSignIn(),
      signOut: () => window.arca.signOut(),
      micAccess: () => window.arca.micAccess(),
      setRecording: (on) => window.arca.setRecording(on),
    }
  : {
      boot: async () => {
        const { status, data } = await webFetch("GET", "/api/arca/me");
        return { version: WEB_VERSION, platform: "web", gate: { blocked: false }, me: status === 200 && data.linked ? data : null, offline: status === 0 };
      },
      api: (m, p, b) => webFetch(m, p, b),
      upload: (p, fields, blob, name) => {
        const form = new FormData();
        for (const [k, v] of Object.entries(fields)) form.set(k, v);
        form.set("file", blob, name);
        return webFetch("POST", p, null, form);
      },
      signIn: () => location.assign("/api/arca/auth/google?flow=teams"),
      cancelSignIn: () => {},
      signOut: () => fetch("/api/arca/auth/logout", { credentials: "same-origin", redirect: "manual" }).catch(() => {}),
      micAccess: async () => true,
      setRecording: (on) => (window.onbeforeunload = on ? (e) => (e.preventDefault(), (e.returnValue = "")) : null),
    };

/* ---------- helpers ---------- */

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const $ = (sel) => root.querySelector(sel);
const $$ = (sel) => [...root.querySelectorAll(sel)];
const fmtDate = (iso) => {
  const d = new Date(iso);
  const sameYear = d.getFullYear() === new Date().getFullYear();
  return d.toLocaleDateString("ko-KR", { year: sameYear ? undefined : "numeric", month: "long", day: "numeric", weekday: "short" });
};
const fmtTime = (iso) => new Date(iso).toLocaleTimeString("ko-KR", { hour: "numeric", minute: "2-digit" });
const fmtClock = (sec) => `${Math.floor(sec / 60)}:${String(Math.floor(sec % 60)).padStart(2, "0")}`;
const fmtDuration = (sec) => (sec >= 3600 ? `${Math.floor(sec / 3600)}시간 ${Math.round((sec % 3600) / 60)}분` : sec >= 60 ? `${Math.round(sec / 60)}분` : `${sec}초`);
const todayKey = () => {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

async function call(method, path, body) {
  const { status, data = {} } = await T.api(method, path, body);
  if (status === 401) {
    S.me = null;
    render();
    throw new Error("로그인이 필요해요.");
  }
  if (status === 0 || status >= 400) throw new Error(data.error || `요청 실패 (${status})`);
  return data;
}

let toastTimer = null;
function toast(text) {
  document.querySelector(".toast")?.remove();
  const el = document.createElement("div");
  el.className = "toast";
  el.setAttribute("role", "status");
  el.textContent = text;
  document.body.appendChild(el);
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.remove(), 2600);
}
const fail = (e) => toast(e.message || "문제가 생겼어요. 다시 시도해 주세요.");

const pet = (size) => `<div class="pet" ${size ? `style="--s:${size}px"` : ""}><img src="${ASSET}pet.png" alt="" /><i></i><i></i></div>`;
const avatar = (p, cls = "") => {
  const name = p?.displayName || p?.email || "";
  return `<div class="avatar ${cls}">${p?.avatarUrl ? `<img src="${esc(p.avatarUrl)}" alt="" referrerpolicy="no-referrer" />` : esc(name.trim().charAt(0).toUpperCase() || "·")}</div>`;
};

const ICON = {
  home: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10.5 12 4l8 6.5V19a1.5 1.5 0 0 1-1.5 1.5H5.5A1.5 1.5 0 0 1 4 19Z"/><path d="M9.5 20.5v-6h5v6"/></svg>`,
  board: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4" width="17" height="16" rx="2.5"/><path d="M9.5 4v16M15 4v16"/></svg>`,
  meetings: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/></svg>`,
  memory: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0-6 6c0 2.2 1.2 3.7 2.4 4.8.8.7 1.1 1.4 1.1 2.2v.5h5v-.5c0-.8.3-1.5 1.1-2.2C16.8 12.7 18 11.2 18 9a6 6 0 0 0-6-6Z"/><path d="M9.5 20h5"/></svg>`,
  search: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>`,
  check: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12.5 4.5 4.5L19 7.5"/></svg>`,
  google: `<svg viewBox="0 0 48 48"><path fill="#FFC107" d="M43.6 20.5H42V20H24v8h11.3C33.7 32.7 29.2 36 24 36c-6.6 0-12-5.4-12-12s5.4-12 12-12c3.1 0 5.8 1.2 7.9 3.1l5.7-5.7C34 6.1 29.3 4 24 4 12.9 4 4 12.9 4 24s8.9 20 20 20 20-8.9 20-20c0-1.3-.1-2.4-.4-3.5z"/><path fill="#FF3D00" d="m6.3 14.7 6.6 4.8C14.7 15.1 19 12 24 12c3.1 0 5.8 1.2 7.9 3.1l5.7-5.7C34 6.1 29.3 4 24 4 16.3 4 9.7 8.3 6.3 14.7z"/><path fill="#4CAF50" d="M24 44c5.2 0 9.9-2 13.4-5.2l-6.2-5.2A11.9 11.9 0 0 1 24 36c-5.2 0-9.6-3.3-11.3-8l-6.5 5C9.5 39.6 16.2 44 24 44z"/><path fill="#1976D2" d="M43.6 20.5H42V20H24v8h11.3a12 12 0 0 1-4.1 5.6l6.2 5.2C37 39.2 44 34 44 24c0-1.3-.1-2.4-.4-3.5z"/></svg>`,
};

const SOURCE_KO = { meeting: "회의", chat: "채팅", desktop: "직접 입력", web: "직접 입력", manual: "직접 입력", mail: "메일", slack: "슬랙" };
const sourceBadge = (s) => `<span class="badge ${s === "meeting" ? "meeting" : ""}">${esc(SOURCE_KO[s] || s)}</span>`;
const STATES = [["todo", "할 일"], ["doing", "진행 중"], ["done", "완료"]];
const NAV = [["home", "홈"], ["meetings", "회의록"], ["board", "할 일"], ["memory", "메모리"]];
const VIEWS = ["home", "meetings", "board", "memory", "settings"];

/* ---------- boot & routing ---------- */

async function start() {
  S.boot = await T.boot();
  document.body.classList.toggle("mac", S.boot.platform === "darwin");
  S.gate = S.boot.gate;
  S.me = S.boot.me;
  const params = new URLSearchParams(location.search);
  const err = params.get("error");
  if (err) history.replaceState(null, "", location.pathname);
  const hash = location.hash.slice(1);
  if (VIEWS.includes(hash)) S.view = hash;
  if (S.me) await signedIn();
  render(err ? { error: "Google 로그인이 취소되었거나 실패했어요. 다시 시도해 주세요." } : {});
}

// Profile first (the sidebar needs it), everything else warms in the background
// so each tab opens on cached data.
async function signedIn() {
  await loadProfile();
  loadEntries().catch(() => {});
  loadTeam().catch(() => {});
  loadMeetings().catch(() => {});
}

async function loadProfile() {
  try {
    S.profile = (await call("GET", "/api/arca/profile")).profile;
  } catch {
    S.profile = null;
  }
}

// One in-flight request per list; callers await the same promise.
const inflight = {};
function once(key, fn) {
  inflight[key] ||= fn().finally(() => delete inflight[key]);
  return inflight[key];
}
async function loadEntries(force) {
  if (S.entries && !force) return;
  await once("entries", async () => (S.entries = (await call("GET", "/api/brain/entries")).entries));
}
async function loadTeam(force) {
  if (S.team && !force) return;
  await once("team", async () => (S.team = await call("GET", "/api/arca/team")));
}
async function loadMeetings(force) {
  if (S.meetings && !force) return;
  await once("meetings", async () => (S.meetings = (await call("GET", "/api/arca/team/meetings")).meetings));
}

function render(state) {
  if (S.gate.blocked) return renderGate();
  if (!S.me) return renderLogin(state);
  // No onboarding gate: Google sign-in seeds the name and photo; edit in settings.
  renderShell();
}

function go(view, extra = {}) {
  S.view = view;
  S.openMeeting = extra.meeting ?? null;
  S.editingTask = null;
  history.replaceState(null, "", `#${view}`);
  renderShell();
  main().scrollTop = 0;
}

window.addEventListener("hashchange", () => {
  const view = location.hash.slice(1);
  if (S.me && VIEWS.includes(view) && view !== S.view) go(view);
});

/* ---------- login ---------- */

function renderLogin(state = {}) {
  root.innerHTML = `
    <div class="center"><div class="card">
      ${pet(120)}
      <h1 class="brand">Arca <span>for Teams</span></h1>
      <p class="lede">팀의 회의와 기억, 할 일을 한곳에서.</p>
      ${state.waiting
        ? `<div class="waiting"><div class="spinner"></div><div>브라우저에서 Google 로그인을 마치면 자동으로 이어져요.</div><button class="link" id="cancel">취소</button></div>`
        : `<button class="btn google" id="google">${ICON.google}Google로 계속하기</button>`}
      ${state.error ? `<div class="error">${esc(state.error)}</div>` : ""}
      ${S.boot.offline ? `<div class="error">Arca 서버에 연결할 수 없어요. 인터넷 연결을 확인해 주세요.</div>` : ""}
    </div></div>
    <div class="foot">v${esc(S.boot.version)}</div>`;
  $("#google")?.addEventListener("click", async () => {
    if (DESKTOP) renderLogin({ waiting: true });
    try {
      await T.signIn();
    } catch {
      renderLogin({ error: "로그인을 시작하지 못했어요. 잠시 후 다시 시도해 주세요." });
    }
  });
  $("#cancel")?.addEventListener("click", () => {
    T.cancelSignIn();
    renderLogin();
  });
}

/* ---------- shell ---------- */

function me() {
  const p = { ...(S.profile || {}) };
  if (!p.displayName?.trim()) p.displayName = S.hint?.name || S.me.email.split("@")[0];
  return p;
}

function renderShell() {
  const p = me();
  root.innerHTML = `
    <div class="shell">
      <aside class="side">
        <div class="side-brand">${pet()}Arca for Teams</div>
        <nav class="nav">
          ${NAV.map(([k, label]) => `<button data-view="${k}" class="${S.view === k ? "on" : ""}" aria-current="${S.view === k ? "page" : "false"}">${ICON[k]}${label}${k === "home" && S.rec ? `<i class="live" aria-label="녹음 중"></i>` : ""}</button>`).join("")}
        </nav>
        <div class="side-foot">
          ${S.update?.state === "ready" ? `<button class="pill" id="restart">업데이트 준비됨 · v${esc(S.update.version)}<b>다시 시작</b></button>` : ""}
          <button class="me ${S.view === "settings" ? "on" : ""}" id="me" title="프로필 · 설정">${avatar(p, "sm")}<div><strong>${esc(p.displayName)}</strong><span>${esc(S.me.email)}</span></div></button>
        </div>
      </aside>
      <main class="main" id="main"></main>
    </div>`;
  $$("[data-view]").forEach((b) => b.addEventListener("click", () => go(b.dataset.view)));
  $("#me").addEventListener("click", () => go("settings"));
  $("#restart")?.addEventListener("click", () => window.arca.installUpdate());
  ({ home: renderHome, meetings: renderMeetings, board: renderBoard, memory: renderMemory, settings: renderSettings })[S.view]();
}

const main = () => $("#main");

function searchBox(key, placeholder) {
  return `<div class="search">${ICON.search}<input class="input" id="q" type="search" placeholder="${placeholder}" value="${esc(S.q[key])}" aria-label="${placeholder}" /></div>`;
}
function bindSearch(key, redraw) {
  const q = $("#q");
  q.addEventListener("input", () => {
    S.q[key] = q.value;
    redraw();
  });
}
const matches = (q, ...fields) => !q || fields.some((f) => String(f || "").toLowerCase().includes(q.toLowerCase()));
const emptyState = (title, body) => `<div class="empty">${pet()}<strong>${title}</strong><p>${body}</p></div>`;
const loading = () => (main().innerHTML = `<div class="loading">불러오는 중…</div>`);

/* ---------- home: the pet is the record button ---------- */

const SLICE_MS = 4 * 60 * 1000; // ~1MB of 32kbps opus, under the transcribe route's 4MB cap

function renderHome() {
  const r = S.rec;
  const last = S.meetings?.[0];
  const state = !r
    ? `<strong>Arca를 누르면 회의 녹음을 시작해요</strong><p>다시 누르면 끝나요. Arca가 정리한 회의록이 회의록에 쌓여요.</p>`
    : r.phase === "recording"
      ? `<strong class="rec-time"><i class="live"></i><span id="clock">${fmtClock((Date.now() - r.startedAt) / 1000)}</span></strong><p>녹음 중이에요. Arca를 다시 누르면 끝나요.</p>`
      : r.phase === "processing"
        ? `<strong>회의록을 정리하고 있어요</strong><p id="progress">${progressText(r)}</p>`
        : `<strong>회의록을 만들지 못했어요</strong><p>${esc(r.error)}</p><div class="row-btns"><button class="btn small primary" id="retry">다시 시도</button><button class="btn small ghost danger" id="discard">녹음 버리기</button></div>`;
  main().innerHTML = `
    <div class="home">
      <button class="pet-btn ${r ? r.phase : ""}" id="petbtn" ${r && r.phase !== "recording" ? "disabled" : ""} aria-label="${r?.phase === "recording" ? "녹음 끝내기" : "회의 녹음 시작"}">
        <span class="ring"></span>${pet(220)}
      </button>
      <div class="home-state">${state}</div>
      ${last && !r ? `<button class="last" id="last"><span>최근 회의록</span><strong>${esc(last.title)}</strong><em>${fmtDate(last.startedAt)} ${fmtTime(last.startedAt)}</em></button>` : ""}
    </div>`;
  $("#petbtn").addEventListener("click", () => (S.rec ? stopRecording() : startRecording()));
  $("#last")?.addEventListener("click", () => go("meetings", { meeting: { kind: "rec", id: last.id } }));
  $("#retry")?.addEventListener("click", () => finishRecording());
  $("#discard")?.addEventListener("click", () => {
    if (!confirm("이 녹음을 버릴까요? 되돌릴 수 없어요.")) return;
    endRecording();
    renderShell();
  });
  if (!S.meetings) loadMeetings().then(() => S.view === "home" && !S.rec && renderHome()).catch(() => {});
}

function progressText(r) {
  const done = r.chunks.filter((c) => c.text != null).length;
  return r.summarizing ? "요약하고 할 일을 찾는 중…" : `음성을 글로 옮기는 중 · ${done}/${r.chunks.length}`;
}

async function startRecording() {
  if (!(await T.micAccess())) return toast("마이크 권한이 필요해요. 시스템 설정 > 개인정보 보호 > 마이크에서 Arca for Teams를 켜 주세요.");
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } });
  } catch {
    return toast("마이크를 열지 못했어요. 마이크 권한과 연결을 확인해 주세요.");
  }
  S.rec = { stream, startedAt: Date.now(), startedIso: new Date().toISOString(), chunks: [], phase: "recording" };
  T.setRecording(true);
  slice();
  S.rec.clock = setInterval(() => {
    const el = document.getElementById("clock");
    if (el && S.rec) el.textContent = fmtClock((Date.now() - S.rec.startedAt) / 1000);
  }, 500);
  renderShell();
}

// Each slice is its own self-contained file (a fresh MediaRecorder), so every
// clip can be transcribed on its own while the meeting is still going.
function slice() {
  const r = S.rec;
  const startedAt = Date.now();
  const parts = [];
  const mime = MediaRecorder.isTypeSupported("audio/webm;codecs=opus") ? "audio/webm;codecs=opus" : "";
  const recorder = new MediaRecorder(r.stream, { ...(mime ? { mimeType: mime } : {}), audioBitsPerSecond: 32000 });
  recorder.ondataavailable = (e) => e.data.size && parts.push(e.data);
  recorder.onstop = () => {
    const seconds = (Date.now() - startedAt) / 1000;
    // A sub-second tail is silence from the stop click; whisper rejects it anyway.
    if (seconds >= 1.5 && parts.length) {
      const chunk = { blob: new Blob(parts, { type: recorder.mimeType || "audio/webm" }), seconds, text: null };
      r.chunks.push(chunk);
      chunk.job = transcribe(chunk, r.chunks.length);
    }
    if (r.phase === "recording") slice();
    else finishRecording();
  };
  recorder.start();
  r.recorder = recorder;
  r.sliceTimer = setTimeout(() => recorder.state === "recording" && recorder.stop(), SLICE_MS);
}

async function transcribe(chunk, n) {
  for (let attempt = 0; attempt < 3; attempt++) {
    const { status, data = {} } = await T.upload(
      "/api/arca/transcribe",
      { language: "ko", audioSeconds: String(Math.round(chunk.seconds)) },
      chunk.blob,
      `meeting-${n}.webm`,
    );
    if (status === 200) {
      chunk.text = String(data.text || "").trim();
      chunk.error = null;
      const el = document.getElementById("progress");
      if (el && S.rec) el.textContent = progressText(S.rec);
      return;
    }
    chunk.error = status === 429 ? "이번 달 사용량을 다 썼어요. 관리자에게 요금제를 확인해 주세요." : data.error || `전사 실패 (${status})`;
    if (status === 400 || status === 401 || status === 429) return;
    await new Promise((res) => setTimeout(res, 1500 * (attempt + 1)));
  }
}

function stopRecording() {
  const r = S.rec;
  if (!r || r.phase !== "recording") return;
  r.phase = "processing";
  clearTimeout(r.sliceTimer);
  clearInterval(r.clock);
  r.durationSec = Math.round((Date.now() - r.startedAt) / 1000);
  r.recorder.stop(); // → onstop → finishRecording()
  r.stream.getTracks().forEach((t) => t.stop());
  renderShell();
}

async function finishRecording() {
  const r = S.rec;
  if (!r) return;
  r.phase = "processing";
  r.summarizing = false;
  if (S.view === "home") renderHome();
  // Retry clips that failed for a transient reason.
  for (const c of r.chunks) if (c.text == null && !c.job) c.job = transcribe(c, r.chunks.indexOf(c) + 1);
  await Promise.all(r.chunks.map((c) => c.job));
  const failed = r.chunks.find((c) => c.text == null);
  if (failed) {
    r.chunks.forEach((c) => c.text == null && (c.job = null));
    return recordingError(failed.error || "음성을 글로 옮기지 못했어요.");
  }
  const transcript = r.chunks.map((c) => c.text).filter(Boolean).join("\n");
  if (!transcript) return recordingError("녹음에서 말소리를 찾지 못했어요. 마이크 입력을 확인해 주세요.");
  r.summarizing = true;
  if (S.view === "home") renderHome();
  try {
    const { meeting } = await call("POST", "/api/arca/team/meetings", { transcript, startedAt: r.startedIso, durationSec: r.durationSec });
    endRecording();
    S.meetings = [meeting, ...(S.meetings || [])];
    toast("회의록이 만들어졌어요");
    go("meetings", { meeting: { kind: "rec", id: meeting.id } });
  } catch (e) {
    recordingError(e.message);
  }
}

function recordingError(message) {
  S.rec.phase = "error";
  S.rec.error = message;
  if (S.view === "home") renderHome();
  else toast(`회의록을 만들지 못했어요: ${message}`);
}

function endRecording() {
  if (!S.rec) return;
  clearInterval(S.rec.clock);
  clearTimeout(S.rec.sliceTimer);
  S.rec.stream.getTracks().forEach((t) => t.stop());
  S.rec = null;
  T.setRecording(false);
}

/* ---------- board (회사 공동 할 일) ---------- */

const memberOf = (id) => S.team.members.find((m) => m.userId === id);
const memberName = (m) => m?.displayName || m?.email?.split("@")[0] || "알 수 없음";
const memberOptions = (selected) =>
  `<option value="">담당자 없음</option>${S.team.members
    .map((m) => `<option value="${m.userId}" ${m.userId === selected ? "selected" : ""}>${esc(memberName(m))}${m.userId === S.team.me ? " (나)" : ""}</option>`)
    .join("")}`;

function dueLabel(due, done) {
  if (!due) return "";
  const utc = (key) => Date.UTC(...key.split("-").map((n, i) => (i === 1 ? n - 1 : +n)));
  const [, m, d] = due.split("-").map(Number);
  const days = Math.round((utc(due) - utc(todayKey())) / 86400000);
  const text = days === 0 ? "오늘 마감" : days === 1 ? "내일 마감" : days < 0 ? `${-days}일 지남` : `${m}월 ${d}일`;
  const cls = done ? "" : days < 0 ? "over" : days <= 1 ? "today" : "";
  return `<span class="due ${cls}" title="마감 ${esc(due)}">${text}</span>`;
}

async function renderBoard() {
  if (!S.team) loading();
  try {
    await loadTeam();
  } catch (e) {
    main().innerHTML = `<div class="page">${emptyState("할 일을 불러오지 못했어요", esc(e.message))}</div>`;
    return;
  }
  main().innerHTML = `
    <div class="page wide">
      <div class="head">
        <h1>회사 할 일<small id="count"></small></h1>
        <div style="display:flex;gap:8px;align-items:center">${S.slack?.connected ? `<button class="btn small" id="slack-import">Slack에서 가져오기</button>` : ""}<div class="seg" role="tablist">
          <button data-filter="all" class="${S.boardFilter === "all" ? "on" : ""}">전체</button>
          <button data-filter="mine" class="${S.boardFilter === "mine" ? "on" : ""}">내 담당</button>
        </div></div>
      </div>
      <div id="slack-panel"></div>
      <form class="adder" id="adder" autocomplete="off">
        <input class="input" id="t-title" maxlength="300" placeholder="할 일을 적고 Enter. 예: 무신사 상세페이지 사진 교체" aria-label="할 일" />
        <select class="select" id="t-who" aria-label="담당자">${memberOptions(S.team.me)}</select>
        <input class="input" type="date" id="t-due" aria-label="마감일" />
        <button class="btn accent small" id="t-add" style="height:36px" disabled>추가</button>
      </form>
      <div class="board" id="board"></div>
      ${S.team.members.length < 2 ? `<p class="note">지금은 이 조직에 ${esc(memberName(S.team.members[0]))}님만 있어요. 같은 조직의 동료가 들어오면 할 일이 함께 보여요.</p>` : ""}
    </div>`;
  $$("[data-filter]").forEach((b) =>
    b.addEventListener("click", () => {
      S.boardFilter = b.dataset.filter;
      $$("[data-filter]").forEach((x) => x.classList.toggle("on", x === b));
      drawBoard();
    }),
  );
  $("#slack-import")?.addEventListener("click", drawSlackPanel);
  if (!S.slack) loadSlack().then(() => S.view === "board" && S.slack?.connected && !$("#slack-import") && renderBoard()).catch(() => {});
  const title = $("#t-title");
  title.addEventListener("input", () => ($("#t-add").disabled = !title.value.trim()));
  $("#adder").addEventListener("submit", async (e) => {
    e.preventDefault();
    const text = title.value.trim();
    if (!text) return;
    $("#t-add").disabled = true;
    try {
      const { task } = await call("POST", "/api/arca/team/tasks", { title: text, assigneeId: $("#t-who").value || null, due: $("#t-due").value || null });
      S.team.tasks.unshift(task);
      title.value = "";
      $("#t-due").value = "";
      drawBoard();
      title.focus();
    } catch (err) {
      fail(err);
      $("#t-add").disabled = false;
    }
  });
  drawBoard();
}

function taskCard(t) {
  const who = memberOf(t.assigneeId);
  if (S.editingTask === t.id) {
    return `<div class="task" data-task="${t.id}" style="cursor:default">
      <form class="task-edit" data-edit-form="${t.id}">
        <textarea class="textarea" name="title" maxlength="300" style="min-height:56px" aria-label="할 일">${esc(t.title)}</textarea>
        <div class="row2">
          <select class="select" name="assigneeId" aria-label="담당자">${memberOptions(t.assigneeId)}</select>
          <input class="input" type="date" name="due" value="${esc(t.due || "")}" aria-label="마감일" />
        </div>
        <select class="select" name="state" aria-label="상태">${STATES.map(([k, l]) => `<option value="${k}" ${k === t.state ? "selected" : ""}>${l}</option>`).join("")}</select>
        <div class="foot2">
          <button type="button" class="btn small ghost danger" data-del-task="${t.id}">삭제</button>
          <div><button type="button" class="btn small ghost" data-cancel-task>취소</button> <button class="btn small primary">저장</button></div>
        </div>
      </form>
    </div>`;
  }
  return `<div class="task ${t.state === "done" ? "done" : ""}" data-task="${t.id}" tabindex="0">
    <button class="check ${t.state === "done" ? "on" : ""}" data-toggle="${t.id}" aria-label="${t.state === "done" ? "완료 취소" : "완료로 표시"}">${t.state === "done" ? ICON.check : ""}</button>
    <div style="min-width:0">
      <div class="task-title">${esc(t.title)}</div>
      <div class="task-meta">
        ${who ? `<span class="who">${avatar(who, "xs")}${esc(memberName(who))}</span>` : `<span class="who" style="color:var(--faint)">담당자 없음</span>`}
        ${dueLabel(t.due, t.state === "done")}
        ${t.sourceKind === "slack" ? `<button class="badge src" data-slack="${esc(t.sourceRef)}">Slack</button>` : t.sourceRef ? `<button class="badge meeting src" data-meeting="${esc(t.sourceRef)}">회의에서</button>` : ""}
      </div>
    </div>
  </div>`;
}

function drawBoard() {
  const all = S.team.tasks;
  const tasks = S.boardFilter === "mine" ? all.filter((t) => t.assigneeId === S.team.me) : all;
  $("#count").textContent = all.filter((t) => t.state !== "done").length || "";
  // Open work by due date (no date last); finished work newest first.
  const byDue = (a, b) => (a.due || "9999").localeCompare(b.due || "9999") || b.createdAt.localeCompare(a.createdAt);
  $("#board").innerHTML = STATES.map(([k, label]) => {
    const col = tasks.filter((t) => t.state === k).sort(k === "done" ? (a, b) => b.updatedAt.localeCompare(a.updatedAt) : byDue);
    return `<section class="col" aria-label="${label}">
      <div class="col-head ${k}"><i></i>${label}<span>${col.length || ""}</span></div>
      ${col.length ? col.map(taskCard).join("") : `<div class="col-empty">${k === "todo" ? "새 할 일을 위에 적어 보세요" : k === "doing" ? "진행 중인 일이 없어요" : "완료한 일이 여기에 쌓여요"}</div>`}
    </section>`;
  }).join("");

  const box = $("#board");
  box.querySelectorAll("[data-toggle]").forEach((b) =>
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      const t = all.find((x) => x.id === b.dataset.toggle);
      saveTask(t, { state: t.state === "done" ? "todo" : "done" });
    }),
  );
  box.querySelectorAll("[data-meeting]").forEach((b) =>
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = b.dataset.meeting;
      go("meetings", { meeting: { kind: S.meetings?.some((m) => m.id === id) ? "rec" : "mem", id } });
    }),
  );
  box.querySelectorAll("[data-slack]").forEach((b) =>
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      window.open(b.dataset.slack, "_blank", "noopener");
    }),
  );
  box.querySelectorAll(".task[tabindex]").forEach((el) => {
    const open = () => ((S.editingTask = el.dataset.task), drawBoard(), $(`[data-edit-form] textarea`)?.focus());
    el.addEventListener("click", open);
    el.addEventListener("keydown", (e) => e.key === "Enter" && e.target === el && open());
  });
  box.querySelector("[data-cancel-task]")?.addEventListener("click", () => ((S.editingTask = null), drawBoard()));
  box.querySelector("[data-edit-form]")?.addEventListener("submit", (e) => {
    e.preventDefault();
    const f = new FormData(e.target);
    const t = all.find((x) => x.id === e.target.dataset.editForm);
    const title = String(f.get("title")).trim();
    if (!title) return toast("할 일 내용을 적어 주세요.");
    saveTask(t, { title, assigneeId: f.get("assigneeId") || null, due: f.get("due") || null, state: f.get("state") });
  });
  box.querySelector("[data-del-task]")?.addEventListener("click", async (e) => {
    if (!confirm("이 할 일을 삭제할까요?")) return;
    const id = e.target.dataset.delTask;
    try {
      await call("DELETE", `/api/arca/team/tasks/${id}`);
      S.team.tasks = all.filter((t) => t.id !== id);
      S.editingTask = null;
      drawBoard();
    } catch (err) {
      fail(err);
    }
  });
}

async function saveTask(t, patch) {
  try {
    const { task } = await call("PATCH", `/api/arca/team/tasks/${t.id}`, patch);
    Object.assign(t, task);
    S.editingTask = null;
    drawBoard();
  } catch (err) {
    fail(err);
  }
}

async function addTask(body) {
  await loadTeam();
  const { task } = await call("POST", "/api/arca/team/tasks", { assigneeId: S.team.me, ...body });
  S.team.tasks.unshift(task);
  toast("회사 할 일에 추가했어요");
  return task;
}

/* ---------- meetings (회의록) ---------- */

// Meetings from the Arca phone/Mac app = the facts it extracted from one
// recording (same sourceRef). Recordings made here are full meeting notes.
function memoryMeetings() {
  const groups = new Map();
  for (const e of S.entries || []) {
    if (e.source !== "meeting") continue;
    const key = e.sourceRef || e.createdAt.slice(0, 10);
    if (!groups.has(key)) groups.set(key, { id: key, facts: [] });
    groups.get(key).facts.push(e);
  }
  return [...groups.values()].map((g) => {
    const facts = g.facts.sort((a, b) => a.createdAt.localeCompare(b.createdAt));
    return { ...g, facts, at: facts[0].createdAt };
  });
}

function allMeetings() {
  const by = (m) => (S.team && m.userId && m.userId !== S.team.me ? memberName(memberOf(m.userId)) : "");
  const recs = (S.meetings || []).map((m) => ({ kind: "rec", id: m.id, at: m.startedAt, title: m.title, sub: m.summary, meta: [by(m), m.durationSec ? fmtDuration(m.durationSec) : ""].filter(Boolean).join(" · "), text: `${m.title} ${m.summary}` }));
  const mems = memoryMeetings().map((m) => ({ kind: "mem", id: m.id, at: m.at, title: m.facts[0].text, sub: m.facts[1]?.text || "", meta: `${m.facts.length}개 항목`, text: m.facts.map((f) => f.text).join(" ") }));
  return [...recs, ...mems].sort((a, b) => b.at.localeCompare(a.at));
}

async function renderMeetings() {
  if (!S.entries || !S.meetings || !S.team) loading();
  try {
    await Promise.all([loadEntries(), loadTeam(), loadMeetings()]);
  } catch (e) {
    main().innerHTML = `<div class="page">${emptyState("회의록을 불러오지 못했어요", esc(e.message))}</div>`;
    return;
  }
  if (S.openMeeting) return S.openMeeting.kind === "rec" ? renderRecording() : renderMemoryMeeting();
  main().innerHTML = `
    <div class="page">
      <div class="head"><h1>회의록<small id="count"></small></h1>${searchBox("meetings", "회의 내용 검색")}</div>
      <div id="list"></div>
    </div>`;
  bindSearch("meetings", drawMeetings);
  drawMeetings();
}

function drawMeetings() {
  const all = allMeetings();
  const list = all.filter((m) => matches(S.q.meetings, m.text));
  $("#count").textContent = all.length || "";
  const box = $("#list");
  if (!all.length) {
    box.innerHTML = emptyState("아직 회의록이 없어요", "홈에서 Arca를 누르면 회의 녹음이 시작되고, 끝나면 정리된 회의록이 여기에 쌓여요.");
    return;
  }
  if (!list.length) {
    box.innerHTML = emptyState("검색 결과가 없어요", `“${esc(S.q.meetings)}”에 맞는 회의가 없어요.`);
    return;
  }
  let day = "";
  const rows = [];
  for (const m of list) {
    const d = fmtDate(m.at);
    if (d !== day) {
      if (day) rows.push(`</div>`);
      rows.push(`<div class="section-label">${d}</div><div class="list">`);
      day = d;
    }
    const tasks = S.team.tasks.filter((t) => t.sourceRef === m.id).length;
    rows.push(`<div class="row click" data-open="${m.kind}:${esc(m.id)}" tabindex="0">
      <div class="tile meeting">${ICON.meetings}</div>
      <div style="min-width:0"><div class="row-title">${esc(m.title)}</div><div class="row-sub">${esc([m.meta, m.sub].filter(Boolean).join(" · "))}</div></div>
      <div class="row-date">${fmtTime(m.at)}${tasks ? ` · 할 일 ${tasks}` : ""}</div></div>`);
  }
  rows.push(`</div>`);
  box.innerHTML = rows.join("");
  box.querySelectorAll("[data-open]").forEach((el) => {
    const open = () => {
      const [kind, ...rest] = el.dataset.open.split(":");
      S.openMeeting = { kind, id: rest.join(":") };
      renderMeetings();
      main().scrollTop = 0;
    };
    el.addEventListener("click", open);
    el.addEventListener("keydown", (e) => e.key === "Enter" && open());
  });
}

const backToMeetings = () => {
  S.openMeeting = null;
  renderMeetings();
};

async function renderRecording() {
  main().innerHTML = `<div class="loading">불러오는 중…</div>`;
  let m;
  try {
    m = (await call("GET", `/api/arca/team/meetings/${S.openMeeting.id}`)).meeting;
  } catch (e) {
    main().innerHTML = `<div class="page">${emptyState("회의록을 열지 못했어요", esc(e.message))}</div>`;
    return;
  }
  if (S.view !== "meetings" || S.openMeeting?.id !== m.id) return;
  const made = new Set(S.team.tasks.filter((t) => t.sourceRef === m.id).map((t) => t.sourceQuote));
  main().innerHTML = `
    <div class="page doc">
      <button class="btn small ghost back" id="back">← 회의록</button>
      <h1>${esc(m.title)}</h1>
      <p class="summary">${fmtDate(m.startedAt)} ${fmtTime(m.startedAt)}${m.durationSec ? ` · ${fmtDuration(m.durationSec)}` : ""}${m.userId && m.userId !== S.team.me ? ` · ${esc(memberName(memberOf(m.userId)))}님이 녹음` : ""}</p>
      <section class="block"><h2>요약</h2><p class="selectable">${esc(m.summary)}</p></section>
      <section class="block"><h2>할 일 ${m.actionItems.length || ""}</h2>
        ${m.actionItems.length
          ? `<div class="list">${m.actionItems
              .map(
                (a, i) => `<div class="row fact"><div><div class="text selectable">${esc(a.title)}</div>
                  ${a.due || a.counterpart ? `<div class="meta" style="margin-top:4px">${[a.counterpart, a.due].filter(Boolean).map(esc).join(" · ")}</div>` : ""}</div>
                  ${made.has(a.title) ? `<span class="made">할 일에 있음</span>` : `<button class="btn small" data-item="${i}">할 일로 만들기</button>`}</div>`,
              )
              .join("")}</div>`
          : `<p class="note" style="margin:0">이 회의에서 정한 할 일은 찾지 못했어요.</p>`}
      </section>
      <details class="block"><summary>전체 녹취록</summary><div class="transcript selectable">${esc(m.transcript)}</div></details>
    </div>`;
  $("#back").addEventListener("click", backToMeetings);
  $$("[data-item]").forEach((b) =>
    b.addEventListener("click", async () => {
      const a = m.actionItems[Number(b.dataset.item)];
      b.disabled = true;
      try {
        const due = a.due ? ` (${a.due})` : "";
        await addTask({ title: `${a.title}${due}`.slice(0, 300), sourceRef: m.id, sourceQuote: a.title });
        b.outerHTML = `<span class="made">할 일에 있음</span>`;
      } catch (err) {
        fail(err);
        b.disabled = false;
      }
    }),
  );
}

function renderMemoryMeeting() {
  const m = memoryMeetings().find((x) => x.id === S.openMeeting.id);
  if (!m) return backToMeetings();
  const made = new Set(S.team.tasks.filter((t) => t.sourceRef === m.id).map((t) => t.sourceQuote));
  main().innerHTML = `
    <div class="page doc">
      <button class="btn small ghost back" id="back">← 회의록</button>
      <h1>${fmtDate(m.at)} 회의</h1>
      <p class="summary">${fmtTime(m.at)} · Arca 앱이 이 회의에서 기억한 ${m.facts.length}개 항목</p>
      <div class="list">${m.facts
        .map(
          (f) => `<div class="row fact"><div class="text selectable">${esc(f.text)}</div>
            ${made.has(f.text) ? `<span class="made">할 일에 있음</span>` : `<button class="btn small" data-task-from="${f.id}">할 일로 만들기</button>`}</div>`,
        )
        .join("")}</div>
      <p class="note">회의 원문과 전체 요약은 녹음한 기기의 Arca 앱에 있어요. 여기에는 Arca가 기억한 핵심만 보여요.</p>
    </div>`;
  $("#back").addEventListener("click", backToMeetings);
  $$("[data-task-from]").forEach((b) =>
    b.addEventListener("click", async () => {
      const f = m.facts.find((x) => x.id === b.dataset.taskFrom);
      b.disabled = true;
      try {
        await addTask({ title: f.text.slice(0, 300), sourceRef: m.id, sourceQuote: f.text });
        b.outerHTML = `<span class="made">할 일에 있음</span>`;
      } catch (err) {
        fail(err);
        b.disabled = false;
      }
    }),
  );
}

/* ---------- memory ---------- */

async function renderMemory() {
  if (!S.entries) loading();
  try {
    await loadEntries();
  } catch (e) {
    main().innerHTML = `<div class="page">${emptyState("메모리를 불러오지 못했어요", esc(e.message))}</div>`;
    return;
  }
  S.memoryShown = 30;
  main().innerHTML = `
    <div class="page">
      <div class="head"><h1>메모리<small id="count"></small></h1>${searchBox("memory", "메모리 검색")}</div>
      <div class="composer">
        <textarea class="textarea" id="new" maxlength="500" placeholder="Arca가 기억할 내용을 적어 주세요. 예: 체리 신제품 런칭은 12월 첫 주" aria-label="새 메모리"></textarea>
        <div class="composer-row"><span class="hint">⌘/Ctrl + Enter로 저장</span><button class="btn small primary" id="add" disabled>기억하기</button></div>
      </div>
      <div id="entries"></div>
    </div>`;
  const input = $("#new");
  const add = $("#add");
  input.addEventListener("input", () => (add.disabled = !input.value.trim()));
  input.addEventListener("keydown", (e) => e.key === "Enter" && (e.metaKey || e.ctrlKey) && add.click());
  add.addEventListener("click", async () => {
    const text = input.value.trim();
    if (!text) return;
    add.disabled = true;
    try {
      await remember({ text, source: DESKTOP ? "desktop" : "web" });
      input.value = "";
      await loadEntries(true);
      drawEntries();
    } catch (e) {
      fail(e);
      add.disabled = false;
    }
  });
  bindSearch("memory", () => ((S.memoryShown = 30), drawEntries()));
  drawEntries();
}

const remember = (e) => call("POST", "/api/brain/remember", { entries: [{ kind: "fact", ...e }] });

function entryRow(e) {
  if (S.editingEntry === e.id) {
    return `<div class="row"><textarea class="textarea" id="edit" maxlength="500" aria-label="메모리 수정">${esc(e.text)}</textarea>
      <div class="composer-row"><span></span><div><button class="btn small ghost" data-cancel>취소</button> <button class="btn small primary" data-save="${e.id}">저장</button></div></div></div>`;
  }
  return `<div class="row" tabindex="0"><div class="text selectable">${esc(e.text)}</div>
    <div class="meta">${sourceBadge(e.source)}<span>${fmtDate(e.createdAt)}</span>
      <span class="actions"><button class="btn small ghost" data-edit="${e.id}">수정</button><button class="btn small ghost danger" data-del="${e.id}">삭제</button></span></div></div>`;
}

// Renders 30 rows, then 30 more each time the end of the list scrolls into view.
function drawEntries() {
  const list = S.entries.filter((e) => matches(S.q.memory, e.text));
  const box = $("#entries");
  $("#count").textContent = S.entries.length || "";
  if (!S.entries.length) {
    box.innerHTML = emptyState("아직 기억한 내용이 없어요", "위 입력칸에 적거나, 홈에서 회의를 녹음하면 여기에 쌓여요.");
    return;
  }
  if (!list.length) {
    box.innerHTML = emptyState("검색 결과가 없어요", `“${esc(S.q.memory)}”에 맞는 메모리가 없어요.`);
    return;
  }
  box.innerHTML = `<div class="list">${list.slice(0, S.memoryShown).map(entryRow).join("")}</div>${list.length > S.memoryShown ? `<button class="more" id="more">${list.length - S.memoryShown}개 더 보기</button>` : ""}`;
  const more = $("#more");
  if (more) {
    const next = () => ((S.memoryShown += 30), drawEntries());
    more.addEventListener("click", next);
    const io = new IntersectionObserver((seen) => seen.some((x) => x.isIntersecting) && (io.disconnect(), next()), { root: main() });
    io.observe(more);
  }
  box.querySelectorAll("[data-edit]").forEach((b) => b.addEventListener("click", () => ((S.editingEntry = b.dataset.edit), drawEntries(), $("#edit").focus())));
  box.querySelector("[data-cancel]")?.addEventListener("click", () => ((S.editingEntry = null), drawEntries()));
  box.querySelector("[data-save]")?.addEventListener("click", async (ev) => {
    const old = S.entries.find((e) => e.id === ev.target.dataset.save);
    const text = $("#edit").value.trim();
    ev.target.disabled = true;
    try {
      if (text && text !== old.text) {
        // The memory ledger is append-only: an edit records the corrected entry
        // (same date, same source) and then retires the old one.
        await remember({ text, source: old.source, sourceRef: old.sourceRef, createdAt: old.createdAt });
        await call("DELETE", `/api/brain/entries/${old.id}`);
        await loadEntries(true);
      }
      S.editingEntry = null;
      drawEntries();
    } catch (e) {
      fail(e);
      ev.target.disabled = false;
    }
  });
  box.querySelectorAll("[data-del]").forEach((b) =>
    b.addEventListener("click", async () => {
      if (!confirm("이 메모리를 삭제할까요?")) return;
      try {
        await call("DELETE", `/api/brain/entries/${b.dataset.del}`);
        S.entries = S.entries.filter((e) => e.id !== b.dataset.del);
        drawEntries();
      } catch (e) {
        fail(e);
      }
    }),
  );
}

/* ---------- settings (opened from the profile block) ---------- */

function profileForm(p) {
  return `
    <div class="avatar-pick">
      <div id="avatar">${avatar(p)}</div>
      <div style="display:grid;gap:4px">
        <button class="btn small" id="photo" type="button">사진 바꾸기</button>
        <span class="hint">Google 프로필 사진을 기본으로 써요</span>
      </div>
      <input type="file" id="file" accept="image/png,image/jpeg,image/webp" hidden />
    </div>
    <div class="field"><label for="name">이름</label><input class="input" id="name" maxlength="120" value="${esc(p.displayName)}" placeholder="홍길동" autocomplete="name" /></div>
    <div class="field"><label for="role">역할 / 팀</label><input class="input" id="role" maxlength="120" value="${esc(p.role)}" placeholder="예: 마케팅팀 · MD" /></div>
    <div class="field"><label for="intro">한 줄 소개</label><input class="input" id="intro" maxlength="200" value="${esc(p.headline)}" placeholder="예: 신제품 런칭과 인플루언서 협업을 맡고 있어요" /></div>
    <div class="error" id="form-error" hidden></div>
    <div><button class="btn primary" id="save" disabled>저장</button></div>`;
}

function bindProfileForm(base) {
  const draft = { ...base };
  const nameEl = $("#name");
  const save = $("#save");
  const sync = () => (save.disabled = !nameEl.value.trim());
  nameEl.addEventListener("input", sync);
  sync();
  $("#photo").addEventListener("click", () => $("#file").click());
  $("#file").addEventListener("change", async (e) => {
    const file = e.target.files[0];
    if (!file) return;
    draft.avatarUrl = await squareThumb(file, 256).catch(() => draft.avatarUrl);
    draft.displayName = nameEl.value;
    $("#avatar").innerHTML = avatar(draft);
  });
  save.addEventListener("click", async () => {
    const name = nameEl.value.trim();
    if (!name) return;
    save.disabled = true;
    const err = $("#form-error");
    err.hidden = true;
    try {
      const body = {
        displayName: name,
        role: $("#role").value.trim() || null,
        headline: $("#intro").value.trim() || null,
        company: base.company ?? null,
        companyUrl: base.companyUrl ?? null,
        avatarUrl: draft.avatarUrl ?? null,
        sources: [...(base.sources || []).filter((s) => s.kind !== "user"), { kind: "user", label: "Arca for Teams", confidence: 1 }],
      };
      S.profile = (await call("PUT", "/api/arca/profile", body)).profile;
      S.team = null; // member names/photos changed
      renderShell();
      toast("프로필을 저장했어요");
    } catch (e) {
      err.textContent = e.message;
      err.hidden = false;
      save.disabled = false;
    }
  });
}

// Center-crop to a square JPEG data URL small enough to live in the profile row.
function squareThumb(file, size) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      const c = document.createElement("canvas");
      c.width = c.height = size;
      const s = Math.min(img.width, img.height);
      c.getContext("2d").drawImage(img, (img.width - s) / 2, (img.height - s) / 2, s, s, 0, 0, size, size);
      URL.revokeObjectURL(img.src);
      resolve(c.toDataURL("image/jpeg", 0.85));
    };
    img.onerror = reject;
    img.src = URL.createObjectURL(file);
  });
}

function renderSettings() {
  const up = S.update;
  const status = !up ? "최신 버전이에요" : up.state === "downloading" ? `새 버전을 내려받는 중${up.percent != null ? ` · ${up.percent}%` : ""}` : up.state === "ready" ? `v${up.version} 준비됨 · 다음 실행 때 설치돼요` : "업데이트 확인 실패";
  main().innerHTML = `
    <div class="page settings">
      <div class="head"><h1>프로필 · 설정</h1></div>
      <section><h2>프로필</h2><div style="display:grid;gap:16px;max-width:440px">${profileForm(me())}</div></section>
      <section><h2>팀</h2><div id="team-box" class="loading" style="padding:0;text-align:left">불러오는 중…</div></section>
      <section><h2>Slack</h2><div id="slack-box" class="hint">불러오는 중…</div></section>
      <section><h2>계정</h2><dl class="kv"><dt>Google 계정</dt><dd>${esc(S.me.email)}</dd></dl>
        <div><button class="btn small" id="logout">로그아웃</button></div></section>
      <section><h2>앱</h2><dl class="kv"><dt>버전</dt><dd>${DESKTOP ? "" : "웹 "}v${esc(S.boot.version)}</dd>${DESKTOP ? `<dt>업데이트</dt><dd>${status}</dd>` : ""}</dl>
        ${up?.state === "ready" ? `<div><button class="btn small primary" id="restart2">지금 다시 시작해 업데이트</button></div>` : ""}</section>
    </div>`;
  bindProfileForm(me());
  drawTeamSettings();
  drawSlackSettings();
  $("#logout").addEventListener("click", async () => {
    if (S.rec) return toast("녹음 중에는 로그아웃할 수 없어요.");
    if (!confirm("로그아웃할까요?")) return;
    await T.signOut();
    if (!DESKTOP) return location.replace("/teams");
    Object.assign(S, { me: null, profile: null, entries: null, team: null, meetings: null, openMeeting: null, view: "home" });
    S.boot.offline = false;
    render();
  });
  $("#restart2")?.addEventListener("click", () => window.arca.installUpdate());
}

/* ---------- team: members, invite link, join with a code ---------- */

const PLAN_KO = { free: "무료", pro: "개인", team: "팀 요금제" };

async function drawTeamSettings() {
  try {
    await loadTeam(true);
  } catch (e) {
    const box = $("#team-box");
    if (box) box.textContent = e.message;
    return;
  }
  const box = $("#team-box");
  if (!box) return;
  const { org, members } = S.team;
  const admin = org?.isAdmin;
  // Joining another team is for someone still on their own (not an admin who already invites).
  const solo = members.length <= 1 && !org?.joinCode;
  box.className = "";
  box.innerHTML = `
    <div style="display:grid;gap:14px">
      <dl class="kv"><dt>팀 이름</dt><dd>${esc(org?.name || "")}</dd><dt>요금제</dt><dd>${esc(PLAN_KO[org?.plan] || org?.plan || "")}</dd></dl>
      <div class="members">${members
        .map(
          (m) => `<div class="member">${avatar(m, "sm")}<div><strong>${esc(memberName(m))}${m.userId === S.team.me ? " (나)" : ""}</strong><span>${esc(m.email)}${m.role ? ` · ${esc(m.role)}` : ""}</span></div>
            ${m.userId === org?.adminUserId ? `<span class="badge admin">관리자</span>` : ""}
            ${admin && m.userId !== S.team.me ? `<button class="btn small ghost danger" data-remove="${m.userId}">내보내기</button>` : ""}</div>`,
        )
        .join("")}</div>
      ${admin
        ? org.joinCode
          ? `<div class="field"><label>초대 링크 · 이 링크로 로그인한 사람은 이 팀에 들어와요</label>
              <div class="invite-box"><input class="input" id="invite-link" readonly value="${esc(inviteLink(org.joinCode))}" /><button class="btn small" id="copy-invite">복사</button></div>
              <span class="hint">초대 코드 <b class="code">${esc(org.joinCode)}</b> · <button class="link" id="rotate-invite">새 링크로 바꾸기</button> (예전 링크는 더 이상 안 돼요)</span></div>`
          : `<div><button class="btn small primary" id="make-invite">초대 링크 만들기</button></div>`
        : ""}
      ${solo
        ? `<div class="field"><label for="join-code">초대 코드로 다른 팀에 합류</label>
            <div class="invite-box"><input class="input" id="join-code" maxlength="20" placeholder="예: K7PX2MQA" autocomplete="off" /><button class="btn small" id="join">합류</button></div></div>`
        : ""}
    </div>`;
  const invite = async (rotate) => {
    if (rotate && !confirm("새 초대 링크를 만들까요? 지금 링크는 더 이상 쓸 수 없어요.")) return;
    try {
      await call("POST", "/api/arca/team/invite", rotate ? { rotate: true } : {});
      drawTeamSettings();
    } catch (e) {
      fail(e);
    }
  };
  $("#make-invite")?.addEventListener("click", () => invite(false));
  $("#rotate-invite")?.addEventListener("click", () => invite(true));
  $("#copy-invite")?.addEventListener("click", async () => {
    const input = $("#invite-link");
    try {
      await navigator.clipboard.writeText(input.value);
    } catch {
      input.select();
      document.execCommand("copy");
    }
    toast("초대 링크를 복사했어요");
  });
  $$("[data-remove]").forEach((b) =>
    b.addEventListener("click", async () => {
      const m = memberOf(b.dataset.remove);
      if (!confirm(`${memberName(m)}님을 팀에서 내보낼까요? 이 분의 메모리는 그대로 남고, 팀 할 일과 회의록은 더 이상 못 봐요.`)) return;
      try {
        await call("DELETE", `/api/arca/team/members/${b.dataset.remove}`);
        toast("팀에서 내보냈어요");
        drawTeamSettings();
      } catch (e) {
        fail(e);
      }
    }),
  );
  $("#join")?.addEventListener("click", async () => {
    const code = $("#join-code").value.trim();
    if (!code) return;
    try {
      const { org: joined } = await call("POST", "/api/arca/team/join", { code });
      S.me.organizationId = joined.id;
      Object.assign(S, { team: null, meetings: null });
      toast(`${joined.name} 팀에 들어왔어요`);
      renderShell();
    } catch (e) {
      fail(e);
    }
  });
}

const API_ORIGIN = DESKTOP ? "https://arca-the-zone-bio.vercel.app" : location.origin;
const inviteLink = (code) => `${API_ORIGIN}/teams/join/${code}`;

/* ---------- Slack: per-person connection, mentions → 할 일 ---------- */

async function loadSlack() {
  S.slack = await call("GET", "/api/arca/slack/me");
  return S.slack;
}

async function drawSlackPanel() {
  const panel = $("#slack-panel");
  if (!panel) return;
  if (panel.dataset.open) {
    delete panel.dataset.open;
    panel.innerHTML = "";
    return;
  }
  panel.dataset.open = "1";
  panel.innerHTML = `<div class="slack-panel"><div class="loading" style="padding:16px">Slack에서 나를 멘션한 메시지를 찾는 중…</div></div>`;
  let items;
  try {
    items = (await call("GET", "/api/arca/slack/mentions")).items;
  } catch (e) {
    panel.innerHTML = `<div class="slack-panel"><p class="error" style="margin:0">${esc(e.message)}</p></div>`;
    return;
  }
  const have = new Set(S.team.tasks.map((t) => t.sourceRef));
  panel.innerHTML = `<div class="slack-panel">
    <div class="slack-head"><strong>최근 2주 동안 나를 멘션했거나 나에게 온 Slack 메시지</strong><button class="btn small ghost" id="slack-close">닫기</button></div>
    ${items.length
      ? `<div class="list">${items
          .map(
            (m, i) => `<div class="row fact"><div><div class="text selectable">${esc(m.text)}</div>
              <div class="meta" style="margin-top:4px">${[m.from, m.channel, `${fmtDate(m.at)} ${fmtTime(m.at)}`].filter(Boolean).map(esc).join(" · ")}</div></div>
              ${have.has(m.permalink) ? `<span class="made">할 일에 있음</span>` : `<button class="btn small" data-slack-item="${i}">할 일로</button>`}</div>`,
          )
          .join("")}</div>`
      : `<p class="note" style="margin:0">최근 2주 동안 나를 멘션한 메시지가 없어요. Slack 기록을 가져오는 중이면 조금 뒤에 다시 열어 보세요.</p>`}
  </div>`;
  $("#slack-close").addEventListener("click", drawSlackPanel);
  $$("[data-slack-item]").forEach((b) =>
    b.addEventListener("click", async () => {
      const m = items[Number(b.dataset.slackItem)];
      b.disabled = true;
      try {
        await addTask({ title: m.text.replace(/\s+/g, " ").slice(0, 200), sourceRef: m.permalink, sourceQuote: m.text.slice(0, 2000) });
        b.outerHTML = `<span class="made">할 일에 있음</span>`;
        drawBoard();
      } catch (err) {
        fail(err);
        b.disabled = false;
      }
    }),
  );
}

async function drawSlackSettings() {
  const box = $("#slack-box");
  if (!box) return;
  let app, mine;
  try {
    [app, mine] = await Promise.all([call("GET", "/api/arca/slack/app"), loadSlack()]);
  } catch (e) {
    box.textContent = e.message;
    return;
  }
  box.className = "";
  if (!app.configured) {
    box.innerHTML = app.isAdmin
      ? `<div style="display:grid;gap:12px;max-width:560px">
          <p class="hint" style="margin:0">팀의 Slack 워크스페이스에 Arca 전용 앱을 하나 만들면, 팀원마다 자기 Slack을 연결해 지난 기록까지 회사 기억으로 가져오고, 나를 멘션한 메시지를 할 일로 만들 수 있어요. Arca는 Slack에 글을 쓰지 않아요.</p>
          <ol class="steps">
            <li>Slack 관리자가 <a href="https://api.slack.com/apps?new_app=1" target="_blank" rel="noopener">api.slack.com/apps</a> › Create New App › From a manifest › 워크스페이스 선택 › 아래 매니페스트를 붙여 넣고 Create</li>
            <li>Install to Workspace로 설치(모든 읽기 권한 허용)</li>
            <li>만든 앱의 Basic Information › App Credentials에서 Client ID, Client Secret, Signing Secret을 아래에 입력</li>
            <li>새 메시지를 실시간으로 받으려면 Event Subscriptions의 Request URL이 <b class="code">${esc(app.eventsUrl)}</b> 인지 확인</li>
          </ol>
          ${app.distributedAvailable ? `<div style="display:grid;gap:6px"><div><button class="btn small primary" id="slack-add">Slack에 추가</button></div><span class="hint">Arca가 만든 앱을 바로 설치해요. Slack 정책상 이 방식은 지난 기록을 대화마다 최근 일부만 가져오고, 새 메시지는 모두 받아요. 회사 전용 앱을 만들면 지난 기록 전체를 가져올 수 있어요(아래).</span></div>` : ""}
          <div style="display:flex;gap:8px;flex-wrap:wrap"><button class="btn small" id="copy-manifest">매니페스트 복사</button><button class="btn small" id="slack-reglink">등록 링크 만들기</button></div>
          <div id="reglink-box"></div>
          <div class="row2"><input class="input" id="slack-id" placeholder="Client ID" autocomplete="off" /><input class="input" id="slack-secret" type="password" placeholder="Client Secret" autocomplete="off" /></div>
          <input class="input" id="slack-signing" type="password" placeholder="Signing Secret (실시간 메시지용)" autocomplete="off" />
          <div><button class="btn small primary" id="slack-save">Slack 앱 등록</button></div>
        </div>`
      : `<p class="hint" style="margin:0">팀 관리자가 Slack 앱을 등록하면 여기서 내 Slack을 연결할 수 있어요.</p>`;
    $("#copy-manifest")?.addEventListener("click", async () => {
      const text = JSON.stringify(app.manifest, null, 2);
      try {
        await navigator.clipboard.writeText(text);
        toast("매니페스트를 복사했어요");
      } catch {
        prompt("매니페스트를 복사해 주세요", text);
      }
    });
    $("#slack-add")?.addEventListener("click", async () => {
      try {
        const { url } = await call("POST", "/api/arca/slack/install");
        window.open(url, "_blank", "noopener");
        toast("브라우저에서 Slack 설치를 마치면 연결돼요");
        for (let i = 0; i < 60 && S.view === "settings"; i++) {
          await new Promise((r) => setTimeout(r, 3000));
          if ((await loadSlack()).appConfigured) return drawSlackSettings();
        }
      } catch (e) {
        fail(e);
      }
    });
    $("#slack-reglink")?.addEventListener("click", async () => {
      try {
        const { url } = await call("POST", "/api/arca/slack/registration-link", {});
        $("#reglink-box").innerHTML = `<div class="field"><label>Slack 앱 주인에게 보낼 등록 링크 · 한 번만 쓸 수 있고 24시간 뒤 만료돼요</label>
          <div class="invite-box"><input class="input" id="reglink" readonly value="${esc(url)}" /><button class="btn small" id="copy-reglink">복사</button></div></div>`;
        $("#copy-reglink").addEventListener("click", async () => {
          await navigator.clipboard.writeText($("#reglink").value).catch(() => ($("#reglink").select(), document.execCommand("copy")));
          toast("등록 링크를 복사했어요");
        });
      } catch (e) {
        fail(e);
      }
    });
    $("#slack-save")?.addEventListener("click", async () => {
      try {
        await call("PUT", "/api/arca/slack/app", { clientId: $("#slack-id").value, clientSecret: $("#slack-secret").value, signingSecret: $("#slack-signing").value.trim() || null });
        toast("Slack 앱을 등록했어요");
        drawSlackSettings();
      } catch (e) {
        fail(e);
      }
    });
    return;
  }
  const line = (p) =>
    !p
      ? ""
      : `${{ queued: "곧 시작", running: "가져오는 중", rate_limited: "Slack 속도 제한으로 잠시 쉬는 중", done: "다 가져왔어요", error: "멈췄어요" }[p.status] || p.status} · 대화 ${p.conversationsDone.toLocaleString()}/${p.conversationsTotal.toLocaleString()} · 메시지 ${p.storedMessages.toLocaleString()}개${p.lastError ? ` · 마지막 오류: ${esc(p.lastError)}` : ""}`;
  box.innerHTML = `<div style="display:grid;gap:10px;max-width:560px">
    ${mine.connected
      ? `<p style="margin:0"><span class="badge admin">연결됨</span> ${esc(mine.teamName || "Slack")} 워크스페이스. 내가 볼 수 있는 대화의 지난 기록을 회사 기억으로 가져와요. 내 DM과 비공개 채널은 그 대화에 있는 사람에게만 보여요.</p>
         <p class="hint" style="margin:0" id="slack-progress">${line(mine.backfill)}</p>
         <div style="display:flex;gap:8px"><button class="btn small" id="slack-again">다시 가져오기</button><button class="btn small ghost" id="slack-off">연결 해제</button></div>`
      : `<p class="hint" style="margin:0">내 Slack 계정을 연결하면 내가 볼 수 있는 대화의 지난 기록을 가져오고, 나를 멘션한 메시지를 할 일로 만들 수 있어요. Arca는 읽기만 하고 Slack에 글을 쓰지 않아요.</p>
         <div><button class="btn small primary" id="slack-on">Slack 연결</button></div>`}
    ${app.isAdmin
      ? `<div class="hint" style="display:grid;gap:6px">
          <span>팀 Slack 앱${app.teamName ? ` · ${esc(app.teamName)}` : ""}${app.eventsReady ? " · 실시간 메시지 켜짐" : " · 실시간 메시지는 Signing Secret 등록 후"} · <button class="link" id="slack-unregister">등록 해제</button></span>
          ${app.orgProgress ? `<span>팀 전체: ${line(app.orgProgress)} · <button class="link" id="slack-all">전체 가져오기</button></span>` : ""}
        </div>`
      : ""}
  </div>`;
  const busy = (p) => p && ["queued", "running", "rate_limited"].includes(p.status);
  if (busy(mine.backfill) || busy(app.orgProgress)) {
    clearTimeout(S.slackPoll);
    S.slackPoll = setTimeout(() => S.view === "settings" && drawSlackSettings(), 5000);
  }
  $("#slack-again")?.addEventListener("click", async () => {
    await call("POST", "/api/arca/slack/backfill", {}).catch(fail);
    drawSlackSettings();
  });
  $("#slack-all")?.addEventListener("click", async () => {
    if (!confirm("연결된 팀원 모두의 Slack 기록을 다시 가져올까요? 이미 가져온 것은 그대로 두고 새 것만 더해요.")) return;
    await call("POST", "/api/arca/slack/backfill", { all: true }).catch(fail);
    drawSlackSettings();
  });
  $("#slack-on")?.addEventListener("click", async () => {
    try {
      const { url } = await call("POST", "/api/arca/slack/connect");
      window.open(url, "_blank", "noopener");
      toast("브라우저에서 Slack 허용을 누르면 연결돼요");
      for (let i = 0; i < 60 && S.view === "settings"; i++) {
        await new Promise((r) => setTimeout(r, 3000));
        if ((await loadSlack()).connected) return drawSlackSettings();
      }
    } catch (e) {
      fail(e);
    }
  });
  $("#slack-off")?.addEventListener("click", async () => {
    if (!confirm("Slack 연결을 해제할까요?")) return;
    await call("DELETE", "/api/arca/slack/me").catch(fail);
    drawSlackSettings();
  });
  $("#slack-unregister")?.addEventListener("click", async () => {
    if (!confirm("팀의 Slack 앱 등록을 해제할까요? 팀원 모두의 Slack 연결이 끊기고, 가져온 Slack 기록도 모두 지워져요.")) return;
    await call("DELETE", "/api/arca/slack/app").catch(fail);
    drawSlackSettings();
  });
}

/* ---------- desktop: sign-in events, updates & the version gate ---------- */

function renderGate() {
  const up = S.update;
  const pct = up?.percent ?? 0;
  root.innerHTML = `
    <div class="gate center"><div class="card">
      ${pet(96)}
      <h1 class="brand" style="font-size:22px">필수 업데이트가 있어요</h1>
      <p class="lede">v${esc(S.gate.minVersion)} 이상이 필요해요. 설치가 끝나면 자동으로 다시 열려요.</p>
      ${up?.state === "error"
        ? `<div class="error">업데이트를 받지 못했어요. 인터넷 연결을 확인해 주세요.</div>`
        : `<div class="bar"><div style="width:${up?.state === "ready" ? 100 : pct}%"></div></div><div class="hint">${up?.state === "ready" ? "설치 중…" : `내려받는 중 ${pct}%`}</div>`}
    </div></div>
    <div class="foot">현재 v${esc(S.boot.version)}</div>`;
}

if (DESKTOP) {
  window.arca.onLinked(async (who) => {
    S.me = who;
    S.hint = who.hint;
    await signedIn();
    render();
  });
  window.arca.onAuthError(() => renderLogin({ error: "Google 로그인이 취소되었거나 실패했어요. 다시 시도해 주세요." }));
  window.arca.onGate((g) => {
    const changed = g.blocked !== S.gate.blocked;
    S.gate = g;
    if (changed && S.boot) render();
  });
  window.arca.onUpdate((u) => {
    S.update = u.state === "downloading" && S.update?.state === "downloading" ? { ...S.update, ...u } : u;
    if (!S.boot) return;
    if (S.gate.blocked) return renderGate();
    // Downloads are silent; only a finished one surfaces (the sidebar pill),
    // and never mid-recording (re-rendering home would be harmless, but quiet wins).
    if (u.state === "ready" && S.me && !S.rec) renderShell();
  });
}

start();
