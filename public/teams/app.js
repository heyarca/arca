/* ARCA for Teams — web (v0.1). Same screens and API as the desktop app
   (github.com/METHEZONE/arca-teams renderer), authenticated by the web session
   cookie instead of a device token. Plain DOM, no build step. */

const VERSION = "0.1.0";
const root = document.getElementById("root");
const S = {
  me: null,
  profile: null,
  view: "board",
  entries: null,
  team: null, // { members, tasks, me }
  openMeeting: null,
  editingEntry: null,
  editingTask: null,
  q: { memory: "", meetings: "" },
  boardFilter: "all",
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
const todayKey = () => {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

async function call(method, path, body) {
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: body ? { "content-type": "application/json" } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  if (res.status === 401) {
    S.me = null;
    render();
    throw new Error("로그인이 필요해요.");
  }
  if (res.status >= 400) throw new Error(data.error || `요청 실패 (${res.status})`);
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
  toastTimer = setTimeout(() => el.remove(), 2400);
}

const fail = (e) => toast(e.message || "문제가 생겼어요. 다시 시도해 주세요.");

const pet = (size) => `<div class="pet" ${size ? `style="--s:${size}px"` : ""}><img src="/teams/pet.png" alt="" /><i></i><i></i></div>`;
const avatar = (p, cls = "") => {
  const name = p?.displayName || p?.email || "";
  return `<div class="avatar ${cls}">${p?.avatarUrl ? `<img src="${esc(p.avatarUrl)}" alt="" referrerpolicy="no-referrer" onerror="this.remove()" />` : esc(name.trim().charAt(0).toUpperCase() || "·")}</div>`;
};

const ICON = {
  board: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4" width="17" height="16" rx="2.5"/><path d="M9.5 4v16M15 4v16"/></svg>`,
  meetings: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/></svg>`,
  memory: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0-6 6c0 2.2 1.2 3.7 2.4 4.8.8.7 1.1 1.4 1.1 2.2v.5h5v-.5c0-.8.3-1.5 1.1-2.2C16.8 12.7 18 11.2 18 9a6 6 0 0 0-6-6Z"/><path d="M9.5 20h5"/></svg>`,
  settings: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8" r="4"/><path d="M4 21c1.2-4 4.3-6 8-6s6.8 2 8 6"/></svg>`,
  search: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>`,
  check: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12.5 4.5 4.5L19 7.5"/></svg>`,
  google: `<svg viewBox="0 0 48 48"><path fill="#FFC107" d="M43.6 20.5H42V20H24v8h11.3C33.7 32.7 29.2 36 24 36c-6.6 0-12-5.4-12-12s5.4-12 12-12c3.1 0 5.8 1.2 7.9 3.1l5.7-5.7C34 6.1 29.3 4 24 4 12.9 4 4 12.9 4 24s8.9 20 20 20 20-8.9 20-20c0-1.3-.1-2.4-.4-3.5z"/><path fill="#FF3D00" d="m6.3 14.7 6.6 4.8C14.7 15.1 19 12 24 12c3.1 0 5.8 1.2 7.9 3.1l5.7-5.7C34 6.1 29.3 4 24 4 16.3 4 9.7 8.3 6.3 14.7z"/><path fill="#4CAF50" d="M24 44c5.2 0 9.9-2 13.4-5.2l-6.2-5.2A11.9 11.9 0 0 1 24 36c-5.2 0-9.6-3.3-11.3-8l-6.5 5C9.5 39.6 16.2 44 24 44z"/><path fill="#1976D2" d="M43.6 20.5H42V20H24v8h11.3a12 12 0 0 1-4.1 5.6l6.2 5.2C37 39.2 44 34 44 24c0-1.3-.1-2.4-.4-3.5z"/></svg>`,
};

const SOURCE_KO = { meeting: "회의", chat: "채팅", desktop: "직접 입력", web: "직접 입력", manual: "직접 입력", mail: "메일", slack: "슬랙" };
const sourceBadge = (s) => `<span class="badge ${s === "meeting" ? "meeting" : ""}">${esc(SOURCE_KO[s] || s)}</span>`;
const STATES = [["todo", "할 일"], ["doing", "진행 중"], ["done", "완료"]];

/* ---------- boot & routing ---------- */

async function start() {
  const err = new URLSearchParams(location.search).get("error");
  if (err) history.replaceState(null, "", location.pathname);
  try {
    const res = await fetch("/api/arca/me", { credentials: "same-origin" });
    const me = res.ok ? await res.json() : null;
    S.me = me?.linked ? me : null;
  } catch {
    S.me = null;
  }
  if (S.me) await loadProfile();
  const hash = location.hash.slice(1);
  if (["board", "meetings", "memory", "settings"].includes(hash)) S.view = hash;
  render(err ? { error: "Google 로그인이 취소되었거나 실패했어요. 다시 시도해 주세요." } : {});
}

async function loadProfile() {
  try {
    S.profile = (await call("GET", "/api/arca/profile")).profile;
  } catch {
    S.profile = null;
  }
}

const needsOnboarding = () => !S.profile?.confirmedAt || !S.profile?.displayName?.trim();

function render(state) {
  if (!S.me) return renderLogin(state);
  if (needsOnboarding()) return renderOnboarding();
  renderShell();
}

/* ---------- login ---------- */

function renderLogin(state = {}) {
  root.innerHTML = `
    <div class="center"><div class="card">
      ${pet(120)}
      <h1 class="brand">ARCA <span>for Teams</span></h1>
      <p class="lede">팀의 회의와 기억, 할 일을 한곳에서.</p>
      <a class="btn google" href="/api/arca/auth/google?flow=teams">${ICON.google}Google로 계속하기</a>
      ${state.error ? `<div class="error">${esc(state.error)}</div>` : ""}
    </div></div>
    <div class="foot">v${VERSION}</div>`;
}

/* ---------- profile form (onboarding + settings) ---------- */

function profileForm(p, submitLabel) {
  return `
    <div class="avatar-pick">
      <div id="avatar">${avatar(p)}</div>
      <div style="display:grid;gap:4px">
        <button class="btn small" id="photo" type="button">사진 선택</button>
        <span class="hint">선택 사항</span>
      </div>
      <input type="file" id="file" accept="image/png,image/jpeg,image/webp" hidden />
    </div>
    <div class="field"><label for="name">이름 <b>*</b></label><input class="input" id="name" maxlength="120" value="${esc(p.displayName)}" placeholder="홍길동" autocomplete="name" /></div>
    <div class="field"><label for="role">역할 / 팀</label><input class="input" id="role" maxlength="120" value="${esc(p.role)}" placeholder="예: 마케팅팀 · MD" /></div>
    <div class="field"><label for="intro">한 줄 소개</label><input class="input" id="intro" maxlength="200" value="${esc(p.headline)}" placeholder="예: 신제품 런칭과 인플루언서 협업을 맡고 있어요" /></div>
    <div class="error" id="form-error" hidden></div>
    <button class="btn primary" id="save" disabled>${submitLabel}</button>`;
}

function bindProfileForm(base, onSaved) {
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
        sources: [...(base.sources || []).filter((s) => s.kind !== "user"), { kind: "user", label: "ARCA for Teams", confidence: 1 }],
      };
      S.profile = (await call("PUT", "/api/arca/profile", body)).profile;
      S.team = null; // member names/photos changed
      onSaved();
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

function renderOnboarding() {
  const p = { ...(S.profile || {}) };
  root.innerHTML = `
    <div class="center"><div class="card onboard">
      ${pet(64)}
      <h1>반가워요. 프로필을 만들어 주세요</h1>
      <p>동료와 ARCA가 당신을 알아볼 수 있도록요. 언제든 바꿀 수 있어요.</p>
      ${profileForm(p, "시작하기")}
    </div></div>`;
  bindProfileForm(p, render);
  $("#name").focus();
}

/* ---------- shell ---------- */

const NAV = [["board", "할 일"], ["meetings", "회의록"], ["memory", "메모리"], ["settings", "프로필"]];

function renderShell() {
  const p = S.profile;
  root.innerHTML = `
    <div class="shell">
      <aside class="side">
        <div class="side-brand">${pet()}ARCA for Teams</div>
        <nav class="nav">
          ${NAV.map(([k, label]) => `<button data-view="${k}" class="${S.view === k ? "on" : ""}" aria-current="${S.view === k ? "page" : "false"}">${ICON[k]}${label}</button>`).join("")}
        </nav>
        <div class="side-foot">
          <div class="me">${avatar(p, "sm")}<div><strong>${esc(p.displayName)}</strong><span>${esc(p.role || S.me.email)}</span></div></div>
        </div>
      </aside>
      <main class="main" id="main"></main>
    </div>`;
  $$("[data-view]").forEach((b) => b.addEventListener("click", () => go(b.dataset.view)));
  ({ board: renderBoard, meetings: renderMeetings, memory: renderMemory, settings: renderSettings })[S.view]();
}

function go(view, extra = {}) {
  S.view = view;
  S.openMeeting = extra.meeting ?? null;
  S.editingTask = null;
  history.replaceState(null, "", `#${view}`);
  renderShell();
  main().scrollTop = 0;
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

async function loadEntries(force) {
  if (S.entries && !force) return;
  S.entries = (await call("GET", "/api/brain/entries")).entries;
}

async function loadTeam(force) {
  if (S.team && !force) return;
  S.team = await call("GET", "/api/arca/team");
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
  loading();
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
        <div class="seg" role="tablist">
          <button data-filter="all" class="${S.boardFilter === "all" ? "on" : ""}">전체</button>
          <button data-filter="mine" class="${S.boardFilter === "mine" ? "on" : ""}">내 담당</button>
        </div>
      </div>
      <form class="adder" id="adder" autocomplete="off">
        <input class="input" id="t-title" maxlength="300" placeholder="할 일을 적고 Enter. 예: 무신사 상세페이지 사진 교체" aria-label="할 일" />
        <select class="select" id="t-who" aria-label="담당자">${memberOptions(S.team.me)}</select>
        <input class="input" type="date" id="t-due" aria-label="마감일" />
        <button class="btn accent small" id="t-add" style="height:36px" disabled>추가</button>
      </form>
      <div class="board" id="board"></div>
      ${S.team.members.length < 2 ? `<p class="note">지금은 이 조직에 ${esc(memberName(S.team.members[0]))}님만 있어요. 같은 조직에 들어온 동료에게 할 일이 함께 보여요.</p>` : ""}
    </div>`;
  $$("[data-filter]").forEach((b) =>
    b.addEventListener("click", () => {
      S.boardFilter = b.dataset.filter;
      $$("[data-filter]").forEach((x) => x.classList.toggle("on", x === b));
      drawBoard();
    }),
  );
  const title = $("#t-title");
  title.addEventListener("input", () => ($("#t-add").disabled = !title.value.trim()));
  $("#adder").addEventListener("submit", async (e) => {
    e.preventDefault();
    const text = title.value.trim();
    if (!text) return;
    $("#t-add").disabled = true;
    try {
      const { task } = await call("POST", "/api/arca/team/tasks", {
        title: text,
        assigneeId: $("#t-who").value || null,
        due: $("#t-due").value || null,
      });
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
        ${t.sourceRef ? `<button class="badge meeting src" data-meeting="${esc(t.sourceRef)}">회의에서</button>` : ""}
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
      go("meetings", { meeting: b.dataset.meeting });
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

/* ---------- meetings (회의록) ---------- */

// A meeting = the facts ARCA extracted from one recording (same sourceRef).
function meetings() {
  const groups = new Map();
  for (const e of S.entries) {
    if (e.source !== "meeting") continue;
    const key = e.sourceRef || e.createdAt.slice(0, 10);
    if (!groups.has(key)) groups.set(key, { id: key, facts: [] });
    groups.get(key).facts.push(e);
  }
  return [...groups.values()]
    .map((g) => {
      const facts = g.facts.sort((a, b) => a.createdAt.localeCompare(b.createdAt));
      return { ...g, facts, at: facts[0].createdAt };
    })
    .sort((a, b) => b.at.localeCompare(a.at));
}

async function renderMeetings() {
  loading();
  try {
    await Promise.all([loadEntries(), loadTeam()]);
  } catch (e) {
    main().innerHTML = `<div class="page">${emptyState("회의록을 불러오지 못했어요", esc(e.message))}</div>`;
    return;
  }
  if (S.openMeeting) return renderMeeting();
  main().innerHTML = `
    <div class="page">
      <div class="head"><h1>회의록<small id="count"></small></h1>${searchBox("meetings", "회의 내용 검색")}</div>
      <div id="list"></div>
    </div>`;
  bindSearch("meetings", drawMeetings);
  drawMeetings();
}

function drawMeetings() {
  const all = meetings();
  const list = all.filter((m) => matches(S.q.meetings, ...m.facts.map((f) => f.text)));
  $("#count").textContent = all.length || "";
  const box = $("#list");
  if (!all.length) {
    box.innerHTML = emptyState("아직 회의록이 없어요", "ARCA 앱으로 회의를 녹음하면 ARCA가 정리한 내용이 여기에 쌓여요.");
    return;
  }
  if (!list.length) {
    box.innerHTML = emptyState("검색 결과가 없어요", `“${esc(S.q.meetings)}”에 맞는 회의가 없어요.`);
    return;
  }
  // Group by day so a long history reads like a calendar.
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
    rows.push(`<div class="row click" data-open="${esc(m.id)}" tabindex="0">
      <div class="tile meeting">${ICON.meetings}</div>
      <div style="min-width:0"><div class="row-title">${esc(m.facts[0].text)}</div><div class="row-sub">${m.facts.length}개 항목${m.facts[1] ? ` · ${esc(m.facts[1].text)}` : ""}</div></div>
      <div class="row-date">${fmtTime(m.at)}${tasks ? ` · 할 일 ${tasks}` : ""}</div></div>`);
  }
  rows.push(`</div>`);
  box.innerHTML = rows.join("");
  box.querySelectorAll("[data-open]").forEach((el) => {
    const open = () => {
      S.openMeeting = el.dataset.open;
      renderMeeting();
      main().scrollTop = 0;
    };
    el.addEventListener("click", open);
    el.addEventListener("keydown", (e) => e.key === "Enter" && open());
  });
}

function renderMeeting() {
  const m = meetings().find((x) => x.id === S.openMeeting);
  if (!m) {
    S.openMeeting = null;
    return renderMeetings();
  }
  const made = new Set(S.team.tasks.filter((t) => t.sourceRef === m.id).map((t) => t.sourceQuote));
  main().innerHTML = `
    <div class="page doc">
      <button class="btn small ghost back" id="back">← 회의록</button>
      <h1>${fmtDate(m.at)} 회의</h1>
      <p class="summary">${fmtTime(m.at)} · ARCA가 이 회의에서 기억한 ${m.facts.length}개 항목</p>
      <div class="list">${m.facts
        .map(
          (f) => `<div class="row fact"><div class="text selectable">${esc(f.text)}</div>
            ${made.has(f.text) ? `<span class="made">할 일에 있음</span>` : `<button class="btn small" data-task-from="${f.id}">할 일로 만들기</button>`}</div>`,
        )
        .join("")}</div>
      <p class="note">회의 원문과 전체 요약은 녹음한 기기의 ARCA 앱에 있어요. 여기에는 ARCA가 기억한 핵심만 보여요.</p>
    </div>`;
  $("#back").addEventListener("click", () => {
    S.openMeeting = null;
    renderMeetings();
  });
  $$("[data-task-from]").forEach((b) =>
    b.addEventListener("click", async () => {
      const f = m.facts.find((x) => x.id === b.dataset.taskFrom);
      b.disabled = true;
      try {
        const { task } = await call("POST", "/api/arca/team/tasks", {
          title: f.text.slice(0, 300),
          assigneeId: S.team.me,
          sourceRef: m.id,
          sourceQuote: f.text,
        });
        S.team.tasks.unshift(task);
        b.outerHTML = `<span class="made">할 일에 있음</span>`;
        toast("회사 할 일에 추가했어요");
      } catch (err) {
        fail(err);
        b.disabled = false;
      }
    }),
  );
}

/* ---------- memory ---------- */

async function renderMemory() {
  loading();
  try {
    await loadEntries();
  } catch (e) {
    main().innerHTML = `<div class="page">${emptyState("메모리를 불러오지 못했어요", esc(e.message))}</div>`;
    return;
  }
  main().innerHTML = `
    <div class="page">
      <div class="head"><h1>메모리<small id="count"></small></h1>${searchBox("memory", "메모리 검색")}</div>
      <div class="composer">
        <textarea class="textarea" id="new" maxlength="500" placeholder="ARCA가 기억할 내용을 적어 주세요. 예: 체리 신제품 런칭은 12월 첫 주" aria-label="새 메모리"></textarea>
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
      await remember({ text, source: "web" });
      input.value = "";
      await loadEntries(true);
      drawEntries();
    } catch (e) {
      fail(e);
      add.disabled = false;
    }
  });
  bindSearch("memory", drawEntries);
  drawEntries();
}

const remember = (e) => call("POST", "/api/brain/remember", { entries: [{ kind: "fact", ...e }] });

function drawEntries() {
  const list = S.entries.filter((e) => matches(S.q.memory, e.text));
  const box = $("#entries");
  $("#count").textContent = S.entries.length || "";
  if (!S.entries.length) {
    box.innerHTML = emptyState("아직 기억한 내용이 없어요", "위 입력칸에 적거나, ARCA 앱으로 회의를 녹음하면 여기에 쌓여요.");
    return;
  }
  if (!list.length) {
    box.innerHTML = emptyState("검색 결과가 없어요", `“${esc(S.q.memory)}”에 맞는 메모리가 없어요.`);
    return;
  }
  // ponytail: renders up to 200 rows; the search box narrows the rest.
  box.innerHTML = `<div class="list">${list
    .slice(0, 200)
    .map((e) =>
      S.editingEntry === e.id
        ? `<div class="row"><textarea class="textarea" id="edit" maxlength="500" aria-label="메모리 수정">${esc(e.text)}</textarea>
             <div class="composer-row"><span></span><div><button class="btn small ghost" data-cancel>취소</button> <button class="btn small primary" data-save="${e.id}">저장</button></div></div></div>`
        : `<div class="row" tabindex="0"><div class="text selectable">${esc(e.text)}</div>
             <div class="meta">${sourceBadge(e.source)}<span>${fmtDate(e.createdAt)}</span></div>
             <div class="actions"><button class="btn small ghost" data-edit="${e.id}">수정</button><button class="btn small ghost danger" data-del="${e.id}">삭제</button></div></div>`,
    )
    .join("")}</div>${list.length > 200 ? `<p class="note">최근 200개만 보여요. 검색으로 나머지를 찾을 수 있어요.</p>` : ""}`;
  box.querySelectorAll("[data-edit]").forEach((b) => b.addEventListener("click", () => ((S.editingEntry = b.dataset.edit), drawEntries(), $("#edit").focus())));
  box.querySelector("[data-cancel]")?.addEventListener("click", () => ((S.editingEntry = null), drawEntries()));
  box.querySelector("[data-save]")?.addEventListener("click", async (ev) => {
    const old = S.entries.find((e) => e.id === ev.target.dataset.save);
    const text = $("#edit").value.trim();
    ev.target.disabled = true;
    try {
      if (text && text !== old.text) {
        // The memory ledger is append-only: an edit retires the old entry and
        // records the corrected one in its place (same date, same source).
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

/* ---------- profile & account ---------- */

function renderSettings() {
  main().innerHTML = `
    <div class="page settings">
      <div class="head"><h1>프로필</h1></div>
      <section><div style="display:grid;gap:16px;max-width:440px">${profileForm(S.profile, "저장")}</div></section>
      <section><h2>계정</h2><dl class="kv"><dt>Google 계정</dt><dd>${esc(S.me.email)}</dd><dt>조직 ID</dt><dd>${esc(S.me.organizationId)}</dd><dt>버전</dt><dd>웹 v${VERSION}</dd></dl>
        <div><button class="btn small" id="logout">로그아웃</button></div></section>
    </div>`;
  bindProfileForm(S.profile, () => {
    renderShell();
    toast("프로필을 저장했어요");
  });
  $("#logout").addEventListener("click", async () => {
    if (!confirm("로그아웃할까요?")) return;
    await fetch("/api/arca/auth/logout", { credentials: "same-origin", redirect: "manual" }).catch(() => {});
    location.replace("/teams");
  });
}

window.addEventListener("hashchange", () => {
  const view = location.hash.slice(1);
  if (S.me && !needsOnboarding() && NAV.some(([k]) => k === view) && view !== S.view) go(view);
});

start();
