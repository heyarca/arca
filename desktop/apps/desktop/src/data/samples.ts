import type { Language } from "../strings/catalog";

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
const ARCAS: { owner: Pair; color: string; level: number; building: Pair; skills: Pair[] }[] = [
  { owner: { en: "@yuna.writes’ Arca", ko: "@yuna.writes의 Arca" }, color: "sky", level: 7,
    building: { en: "Turning voice notes into a weekly newsletter draft", ko: "음성 메모를 주간 뉴스레터 초안으로" },
    skills: [{ en: "Recording", ko: "녹음" }, { en: "Email drafts", ko: "메일 초안" }] },
  { owner: { en: "@dohyun.dev’ Arca", ko: "@dohyun.dev의 Arca" }, color: "pine", level: 12,
    building: { en: "Sorting bug reports into a Monday fix list", ko: "버그 제보를 월요일 수정 목록으로" },
    skills: [{ en: "Web build", ko: "웹 만들기" }, { en: "Daily brief", ko: "아침 브리핑" }] },
  { owner: { en: "@sori.cooks’ Arca", ko: "@sori.cooks의 Arca" }, color: "violet", level: 4,
    building: { en: "A grocery list built from the recipes she saved", ko: "저장한 레시피로 만드는 장보기 목록" },
    skills: [{ en: "Sheets", ko: "시트" }, { en: "Daily brief", ko: "아침 브리핑" }] },
  { owner: { en: "@minji.studies’ Arca", ko: "@minji.studies의 Arca" }, color: "cream", level: 9,
    building: { en: "A study planner that reads her lecture recordings", ko: "강의 녹음을 읽는 공부 플래너" },
    skills: [{ en: "Recording", ko: "녹음" }, { en: "Quizzes", ko: "퀴즈" }] },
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
    arcas: ARCAS.map((a) => ({ owner: pick(lang, a.owner), color: a.color, level: a.level, building: pick(lang, a.building), skills: a.skills.map((s) => pick(lang, s)) })),
  };
}
