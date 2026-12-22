import type { Language } from "../strings/catalog";

// Preview content for empty places: what a filled Memory looks like.
// It is only ever rendered inside <Sample>, which tags it "Sample", dims it and makes it inert, and
// only when the real source has nothing. Names and numbers are made up and never mixed into real lists.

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
export function samples(lang: Language) {
  return {
    recordings: RECORDINGS.map((r) => ({ title: pick(lang, r.title), minutes: r.minutes, ready: r.ready })),
    people: PEOPLE.map((p) => ({ name: pick(lang, p.name), detail: pick(lang, p.detail), promises: p.promises, news: pick(lang, p.news) })),
    projects: PROJECTS.map((p) => ({ name: pick(lang, p.name), detail: pick(lang, p.detail) })),
    writings: WRITINGS.map((w) => pick(lang, w)),
    day: { title: pick(lang, DAY.title), summary: pick(lang, DAY.summary), decision: pick(lang, DAY.decision), promise: pick(lang, DAY.promise),
      people: PEOPLE.slice(0, 2).map((p) => pick(lang, p.name)) },
  };
}
