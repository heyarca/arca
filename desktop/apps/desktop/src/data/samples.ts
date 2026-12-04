import type { Language } from "../strings/catalog";
import type { WorldAgent, WorldDepartment } from "./contract";

// Preview content for empty places: what a filled Memory, Insights, Connect or Explore looks like.
// It is only ever rendered inside <Sample>, which tags it "Sample", dims it and makes it inert, and
// only when the real source has nothing. Names and numbers are made up and never mixed into real lists.
// Each place gets its own slice of one life: Memory has the core cast (Hana, Leo, Sara), Insights and
// Connect have other people, World has other Arcas by handle. Don't reuse a name across places.

type Pair = { en: string; ko: string };
const pick = (lang: Language, pair: Pair) => pair[lang];

const RECORDINGS: { title: Pair; minutes: number; ready: boolean }[] = [
  { title: { en: "Weekly team sync", ko: "주간 팀 회의" }, minutes: 32, ready: true },
  { title: { en: "Coffee chat with Hana", ko: "하나 님과 커피챗" }, minutes: 18, ready: true },
  { title: { en: "Investor call", ko: "투자자 통화" }, minutes: 45, ready: false },
];
const PEOPLE: { name: Pair; detail: Pair; promises: number; news: Pair }[] = [
  { name: { en: "Hana Kim", ko: "김하나" }, detail: { en: "Lumen · Designer", ko: "루멘 · 디자이너" }, promises: 1,
    news: { en: "Shared the session “Pop-up checklist”", ko: "‘팝업 체크리스트’ 세션을 보냈어요" } },
  { name: { en: "Leo Park", ko: "박준" }, detail: { en: "Northwind · Investor", ko: "노스윈드 · 투자자" }, promises: 2,
    news: { en: "Their Arca learned meeting-note summaries", ko: "Arca가 회의록 요약을 배웠어요" } },
  { name: { en: "Sara Lee", ko: "이서연" }, detail: { en: "Co-founder", ko: "공동창업자" }, promises: 0,
    news: { en: "Finished “Landing page copy” with Arca", ko: "Arca와 ‘랜딩 문구’를 끝냈어요" } },
];
const MET: { name: Pair; promises: number }[] = [
  { name: { en: "Taemin Kang", ko: "강태민" }, promises: 2 },
  { name: { en: "Yuri Shin", ko: "신유리" }, promises: 1 },
  { name: { en: "Jihu Moon", ko: "문지후" }, promises: 0 },
];
const CONTACTS: { name: Pair; detail: Pair; promises: number; news: Pair }[] = [
  { name: { en: "Doyun Han", ko: "한도윤" }, detail: { en: "Dalmuri Café · Owner", ko: "카페 달무리 · 사장님" }, promises: 1,
    news: { en: "Their Arca set up a weekly order reminder", ko: "Arca가 주간 발주 알림을 만들었어요" } },
  { name: { en: "Sejin Oh", ko: "오세진" }, detail: { en: "College friend", ko: "대학 동기" }, promises: 0,
    news: { en: "Shared the session “Busan weekend plan”", ko: "‘부산 주말 코스’ 세션을 보냈어요" } },
  { name: { en: "Haeun Ryu", ko: "류하은" }, detail: { en: "Hanbit Labs · Engineer", ko: "한빛랩 · 개발자" }, promises: 1,
    news: { en: "Their Arca learned to draft release notes", ko: "Arca가 릴리스 노트 초안 쓰기를 배웠어요" } },
];
const PROJECTS: { name: Pair; detail: Pair }[] = [
  { name: { en: "Autumn pop-up", ko: "가을 팝업" }, detail: { en: "3 people · 2 decisions", ko: "3명 · 결정 2개" } },
  { name: { en: "Seed round deck", ko: "시드 투자 덱" }, detail: { en: "2 people · 1 decision", ko: "2명 · 결정 1개" } },
  { name: { en: "App redesign", ko: "앱 리뉴얼" }, detail: { en: "4 people", ko: "4명" } },
];
const WRITINGS: Pair[] = [
  { en: "This week, product before hiring.", ko: "이번 주는 채용보다 제품에 집중한다." },
  { en: "Ask Leo for the term sheet by Friday.", ko: "금요일까지 준 님께 텀시트를 받아 둔다." },
  { en: "Keep the onboarding to one screen.", ko: "온보딩은 한 화면으로 끝낸다." },
];
const DAY = {
  title: { en: "Tuesday, November 24", ko: "11월 24일 화요일" },
  summary: {
    en: "A full day on the pop-up: you met Hana about pricing, settled the opening date and recorded the team sync.",
    ko: "팝업 준비로 꽉 찬 하루였어요. 하나 님과 가격을 맞췄고, 오픈 날짜를 정했고, 팀 회의를 녹음했어요.",
  },
  decision: { en: "The pop-up opens on December 5.", ko: "팝업은 12월 5일에 연다." },
  promise: { en: "Send Hana the price list", ko: "하나 님께 가격표 보내기" },
};
const INSIGHTS: Pair[] = [
  { en: "Your longest chats start after 9 p.m. Writing down tomorrow’s first task before bed would make the morning easier.",
    ko: "대화는 밤 9시 이후에 가장 길어져요. 자기 전에 내일 첫 일을 적어 두면 아침이 한결 가벼워요." },
  { en: "Your meetings bunch up on Tuesday afternoons. Moving two of them frees a two-hour focus block.",
    ko: "화요일 오후에 회의가 몰려요. 두 개만 옮기면 두 시간짜리 집중 시간이 생겨요." },
];
const PLACES: { name: Pair; count: number }[] = [
  { name: { en: "Newsletter drafts", ko: "뉴스레터 초안" }, count: 9 },
  { name: { en: "Moving house", ko: "이사 준비" }, count: 5 },
  { name: { en: "Quick chats", ko: "가벼운 대화" }, count: 3 },
];
const THREADS: Pair[] = [
  { en: "Draft a reply to the landlord", ko: "집주인께 보낼 답장 쓰기" },
  { en: "Sort this week’s receipts", ko: "이번 주 영수증 정리" },
];
// Other people's Arcas for World's Explore: who they are, what their Arca does for them, and the
// few skills it leans on, each with the prompt that "Try it" puts in the composer. Made up; shown with
// the Sample tag until Arcas can connect. Bundled here so Explore works signed out and offline.
type Skill = { name: Pair; prompt: Pair };
const ARCAS: { handle: string; color: string; level: number; does: Pair; book: Skill[] }[] = [
  { handle: "@yuna.writes", color: "sky", level: 7,
    does: { en: "Turns her voice notes into a weekly newsletter draft", ko: "음성 메모를 주간 뉴스레터 초안으로 바꿔 줘요" },
    book: [
      { name: { en: "Voice note to draft", ko: "음성 메모로 초안" }, prompt: { en: "Turn my latest voice notes into a newsletter draft with a subject line", ko: "최근 음성 메모로 제목까지 있는 뉴스레터 초안을 써 줘" } },
      { name: { en: "Subject line options", ko: "제목 후보 만들기" }, prompt: { en: "Give me 5 subject lines for this draft, short and specific", ko: "이 초안에 어울리는 짧고 구체적인 제목 5개를 줘" } },
      { name: { en: "Sunday reminder", ko: "일요일 발송 알림" }, prompt: { en: "Remind me every Sunday at 6 pm to review the newsletter draft", ko: "매주 일요일 저녁 6시에 뉴스레터 초안을 확인하라고 알려 줘" } },
    ] },
  { handle: "@dohyun.dev", color: "pine", level: 12,
    does: { en: "Sorts bug reports into a Monday fix list", ko: "버그 제보를 월요일 수정 목록으로 정리해 줘요" },
    book: [
      { name: { en: "Triage reports", ko: "제보 분류" }, prompt: { en: "Group this week's bug reports by cause and rank them by how many users they hit", ko: "이번 주 버그 제보를 원인별로 묶고 영향 받는 사용자 순으로 정렬해 줘" } },
      { name: { en: "Review a diff", ko: "변경 사항 리뷰" }, prompt: { en: "Review my current diff for bugs and missing tests", ko: "지금 변경 사항에서 버그와 빠진 테스트를 찾아 줘" } },
      { name: { en: "Release notes", ko: "릴리스 노트" }, prompt: { en: "Draft release notes from the commits since the last tag", ko: "지난 태그 이후 커밋으로 릴리스 노트 초안을 써 줘" } },
      { name: { en: "Daily brief", ko: "아침 브리핑" }, prompt: { en: "Give me a 5-line brief of what changed overnight in my projects", ko: "밤사이 내 프로젝트에서 바뀐 것을 5줄로 브리핑해 줘" } },
    ] },
  { handle: "@haneul.pm", color: "violet", level: 9,
    does: { en: "Keeps every meeting's decisions and owners in one place", ko: "회의마다 결정과 담당자를 한곳에 모아 줘요" },
    book: [
      { name: { en: "Meeting to decisions", ko: "회의에서 결정만 뽑기" }, prompt: { en: "List the decisions and owners from my last meeting", ko: "지난 회의에서 나온 결정과 담당자를 정리해 줘" } },
      { name: { en: "Follow-up messages", ko: "후속 메시지 초안" }, prompt: { en: "Draft a short follow-up message for each owner from the last meeting", ko: "지난 회의 담당자별로 짧은 후속 메시지 초안을 써 줘" } },
      { name: { en: "Weekly status", ko: "주간 현황 정리" }, prompt: { en: "Write this week's status update from my chats and meetings", ko: "이번 주 대화와 회의로 주간 현황을 써 줘" } },
      { name: { en: "Roadmap check", ko: "로드맵 점검" }, prompt: { en: "Check my notes for commitments that slipped past their date", ko: "메모에서 날짜가 지난 약속이 있는지 찾아 줘" } },
    ] },
  { handle: "@minji.studies", color: "cream", level: 9,
    does: { en: "A study planner that reads her lecture recordings", ko: "강의 녹음을 읽고 공부 계획을 짜 줘요" },
    book: [
      { name: { en: "Lecture summary", ko: "강의 요약" }, prompt: { en: "Summarize my latest lecture recording into key points", ko: "가장 최근 강의 녹음을 핵심만 요약해 줘" } },
      { name: { en: "Quiz me", ko: "퀴즈 내기" }, prompt: { en: "Quiz me on the last lecture, 5 questions, one at a time", ko: "지난 강의로 퀴즈 5개를 한 문제씩 내 줘" } },
      { name: { en: "Exam plan", ko: "시험 계획표" }, prompt: { en: "Plan my study hours until the exam from my calendar", ko: "캘린더를 보고 시험 전까지 공부 시간표를 짜 줘" } },
    ] },
  { handle: "@seoyeon.design", color: "blush", level: 6,
    does: { en: "Collects feedback on her designs into a clear to-do list", ko: "시안에 받은 피드백을 할 일 목록으로 모아 줘요" },
    book: [
      { name: { en: "Feedback to to-dos", ko: "피드백을 할 일로" }, prompt: { en: "Turn the feedback in my last meeting into a design to-do list", ko: "지난 회의에서 받은 피드백을 디자인 할 일 목록으로 바꿔 줘" } },
      { name: { en: "Handoff notes", ko: "개발 전달 노트" }, prompt: { en: "Write handoff notes for the developer from this design chat", ko: "이 대화를 바탕으로 개발자에게 줄 전달 노트를 써 줘" } },
      { name: { en: "Case study outline", ko: "포트폴리오 개요" }, prompt: { en: "Outline a portfolio case study from my project notes", ko: "프로젝트 메모로 포트폴리오 사례 개요를 잡아 줘" } },
    ] },
  { handle: "@tomcreates", color: "red", level: 11,
    does: { en: "Plans his weekly videos from comments and a content calendar", ko: "댓글과 콘텐츠 캘린더로 주간 영상을 기획해 줘요" },
    book: [
      { name: { en: "Video ideas", ko: "영상 아이디어" }, prompt: { en: "Suggest 5 video ideas from the questions people asked in my comments", ko: "댓글에서 사람들이 물은 질문으로 영상 아이디어 5개를 내 줘" } },
      { name: { en: "Script outline", ko: "대본 개요" }, prompt: { en: "Outline a 6-minute video script with a strong hook", ko: "훅이 강한 6분짜리 영상 대본 개요를 잡아 줘" } },
      { name: { en: "Title and thumbnail text", ko: "제목과 썸네일 문구" }, prompt: { en: "Write 6 title and thumbnail text pairs for this video", ko: "이 영상에 어울리는 제목과 썸네일 문구 6쌍을 써 줘" } },
      { name: { en: "Upload checklist", ko: "업로드 체크리스트" }, prompt: { en: "Make an upload checklist for this week's video", ko: "이번 주 영상 업로드 체크리스트를 만들어 줘" } },
    ] },
  { handle: "@jiwoo.lab", color: "teal", level: 14,
    does: { en: "Reads papers with her and keeps a running literature note", ko: "논문을 같이 읽고 문헌 노트를 이어서 써 줘요" },
    book: [
      { name: { en: "Paper summary", ko: "논문 요약" }, prompt: { en: "Summarize this paper: question, method, result, limits", ko: "이 논문을 문제, 방법, 결과, 한계로 요약해 줘" } },
      { name: { en: "Compare papers", ko: "논문 비교" }, prompt: { en: "Compare these two papers in a small table", ko: "이 논문 두 편을 작은 표로 비교해 줘" } },
      { name: { en: "Literature note", ko: "문헌 노트 갱신" }, prompt: { en: "Add this paper to my literature note with one line on why it matters", ko: "이 논문을 왜 중요한지 한 줄과 함께 문헌 노트에 추가해 줘" } },
    ] },
  { handle: "@marcus.sells", color: "orange", level: 8,
    does: { en: "Preps every sales call and drafts the follow-up", ko: "영업 통화 전에 준비하고 후속 메일까지 써 줘요" },
    book: [
      { name: { en: "Call prep", ko: "통화 준비" }, prompt: { en: "Prep me for my next call: who they are, what we said last time, what to ask", ko: "다음 통화를 준비해 줘. 상대가 누구인지, 지난번 이야기, 물어볼 것" } },
      { name: { en: "Follow-up email", ko: "후속 메일 초안" }, prompt: { en: "Draft a follow-up email after my last call, under 120 words", ko: "지난 통화 뒤에 보낼 후속 메일을 120단어 이내로 써 줘" } },
      { name: { en: "Pipeline check", ko: "진행 상황 점검" }, prompt: { en: "Which deals have had no reply for a week? List them with the last message", ko: "일주일 넘게 답이 없는 건을 마지막 메시지와 함께 알려 줘" } },
    ] },
  { handle: "@soo.mom", color: "green", level: 5,
    does: { en: "Keeps the family calendar, school notices and dinner plans straight", ko: "가족 일정과 학교 알림, 저녁 메뉴를 챙겨 줘요" },
    book: [
      { name: { en: "School notices", ko: "학교 알림장 정리" }, prompt: { en: "Pull the dates and to-bring items out of the school notice I pasted", ko: "붙여 넣은 학교 알림장에서 날짜와 준비물을 뽑아 줘" } },
      { name: { en: "Weekly dinners", ko: "한 주 저녁 메뉴" }, prompt: { en: "Plan 5 easy dinners this week and a grocery list", ko: "이번 주 쉬운 저녁 5개와 장보기 목록을 짜 줘" } },
      { name: { en: "Family calendar", ko: "가족 일정 모으기" }, prompt: { en: "Put this week's family plans into one list by day", ko: "이번 주 가족 일정을 요일별로 한 목록에 모아 줘" } },
    ] },
];
const FLOOR_TITLES_KO: Record<string, string> = {
  "Fix the sign-in loop": "로그인 반복 고치기", "Review the diff": "변경 사항 리뷰", "Ship build 78": "빌드 78 배포", "Release notes draft": "릴리스 노트 초안",
  "Render the intro": "인트로 렌더링", "Pricing research": "가격 리서치", "Check the captions": "자막 점검",
};
const FLOOR_AGENTS: { project: Pair; agents: [string, string, string, string, string][] }[] = [
  { project: { en: "Arca app", ko: "Arca 앱" }, agents: [
    ["Fix the sign-in loop", "builder", "working", "claude-opus-5-5", "claudeAgent"],
    ["Review the diff", "reviewer", "working", "gpt-6.2-astra", "codex"],
    ["Ship build 78", "ops", "approval", "gpt-6.2-sol", "codex"],
    ["Release notes draft", "builder", "done", "claude-sonnet-5-5", "claudeAgent"],
  ] },
  { project: { en: "Launch video", ko: "런칭 영상" }, agents: [
    ["Render the intro", "content", "working", "claude-sonnet-5-5", "claudeAgent"],
    ["Pricing research", "researcher", "idle", "gemini-3-pro", "gemini"],
    ["Check the captions", "reviewer", "failed", "claude-haiku-5-5", "claudeAgent"],
  ] },
];

export function samples(lang: Language) {
  return {
    recordings: RECORDINGS.map((r) => ({ title: pick(lang, r.title), minutes: r.minutes, ready: r.ready })),
    met: MET.map((p) => ({ name: pick(lang, p.name), promises: p.promises })),
    contacts: CONTACTS.map((p) => ({ name: pick(lang, p.name), detail: pick(lang, p.detail), promises: p.promises, news: pick(lang, p.news) })),
    people: PEOPLE.map((p) => ({ name: pick(lang, p.name), detail: pick(lang, p.detail), promises: p.promises, news: pick(lang, p.news) })),
    projects: PROJECTS.map((p) => ({ name: pick(lang, p.name), detail: pick(lang, p.detail) })),
    writings: WRITINGS.map((w) => pick(lang, w)),
    day: { title: pick(lang, DAY.title), summary: pick(lang, DAY.summary), decision: pick(lang, DAY.decision), promise: pick(lang, DAY.promise),
      people: PEOPLE.slice(0, 2).map((p) => pick(lang, p.name)) },
    insights: INSIGHTS.map((i) => pick(lang, i)),
    places: PLACES.map((p) => ({ name: pick(lang, p.name), count: p.count })),
    threads: THREADS.map((t) => pick(lang, t)),
    arcas: ARCAS.map((a) => ({ handle: a.handle, color: a.color, level: a.level, does: pick(lang, a.does),
      book: a.book.map((skill) => ({ name: pick(lang, skill.name), prompt: pick(lang, skill.prompt) })) })),
    /** What a busy floor looks like: two departments, one agent per pose and role. */
    floor: FLOOR_AGENTS.map((d, i) => ({ id: `sample-${i}`, title: pick(lang, d.project), agents: d.agents.map(([title, role, status, model, provider], j): WorldAgent => ({
      id: `sample-${i}-${j}`, title: lang === "ko" ? FLOOR_TITLES_KO[title] ?? title : title, model, provider, role: role as WorldAgent["role"], status: status as WorldAgent["status"],
      startedAt: null, updatedAt: null, parentId: null, lastLine: "" })) })) satisfies WorldDepartment[],
  };
}
