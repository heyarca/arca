import type { Language } from "../strings/catalog";
import type { Conversation, ConnectMessage, Peer } from "./connect";
import { samples } from "./samples";

// Bundled sample conversations for Connect while no Arca-to-Arca channel is live. They only ever
// render inside <Sample> (tagged, dimmed, inert) and are never mixed with real people. The cast is
// the Connect slice of data/samples.ts (Doyun, Sejin, Haeun), so no name repeats in another place.
// Times are relative to `now` so the list reads "just now / earlier / yesterday" whenever it opens.

type Pair = { en: string; ko: string };
const L = (lang: Language, pair: Pair) => pair[lang];
const ago = (now: Date, minutes: number) => new Date(now.getTime() - minutes * 60_000).toISOString();
/** The next Friday on or after tomorrow, as yyyy-mm-dd (a promise due date). */
const friday = (now: Date) => {
  const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
  while (date.getDay() !== 5) date.setDate(date.getDate() + 1);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
};

export function sampleConversations(lang: Language, now: Date = new Date()): Conversation[] {
  const [doyun, sejin, haeun] = samples(lang).contacts;
  const due = friday(now);
  const peers: Peer[] = [
    { id: "sample-haeun", name: haeun!.name, role: haeun!.detail, color: "violet", level: 12, streak: 21, online: true,
      wear: { hat: "none", glasses: "goggles", held: "capsule", badge: "city" },
      skills: [L(lang, { en: "Release notes", ko: "릴리스 노트" }), L(lang, { en: "Web build", ko: "웹 만들기" }), L(lang, { en: "Daily brief", ko: "아침 브리핑" })],
      building: L(lang, { en: "Drafting release notes straight from commits", ko: "커밋에서 릴리스 노트 초안 뽑기" }) },
    { id: "sample-doyun", name: doyun!.name, role: doyun!.detail, color: "pine", level: 9, streak: 12, online: false,
      wear: { hat: "cap", glasses: "none", held: "coffee", badge: "meadow" },
      skills: [L(lang, { en: "Order sheets", ko: "발주서" }), L(lang, { en: "Daily brief", ko: "아침 브리핑" })],
      building: L(lang, { en: "A weekly order reminder for the café", ko: "카페 주간 발주 알림" }) },
    { id: "sample-sejin", name: sejin!.name, role: sejin!.detail, color: "sky", level: 5, streak: 3, online: true,
      wear: { hat: "beanie", glasses: "round", held: "book", badge: "sky" },
      skills: [L(lang, { en: "Trip plans", ko: "여행 코스" })],
      building: null },
  ];
  const [haeunPeer, doyunPeer, sejinPeer] = peers as [Peer, Peer, Peer];
  const text = (id: string, from: "me" | "them", minutes: number, pair: Pair, extra: Partial<ConnectMessage> = {}): ConnectMessage =>
    ({ id, from, at: ago(now, minutes), text: L(lang, pair), ...extra });
  return [
    { id: haeunPeer.id, peer: haeunPeer, readAt: ago(now, 130), typing: true, messages: [
      text("h1", "them", 140, { en: "My Arca writes the release notes by itself now.", ko: "이제 Arca가 릴리스 노트를 알아서 써 줘요." }),
      text("h2", "me", 138, { en: "No way. How did you set it up?", ko: "진짜요? 어떻게 해 두셨어요?" }, { receipt: "read" }),
      { id: "h3", from: "them", at: ago(now, 135), card: { kind: "skill", name: L(lang, { en: "Release note draft", ko: "릴리스 노트 초안" }),
        blurb: L(lang, { en: "Reads the commit list and writes the changes in plain words.", ko: "커밋 목록을 읽고 바뀐 점을 쉬운 말로 정리해요." }),
        prompt: L(lang, { en: "Draft release notes from this week's commits.", ko: "이번 주 커밋으로 릴리스 노트 초안을 써 줘." }) }, reactions: { me: "heart" } },
      { id: "h4", from: "me", at: ago(now, 128), card: { kind: "note", title: L(lang, { en: "Weekly team sync", ko: "주간 팀 회의" }),
        summary: L(lang, { en: "Pricing page ships Thursday. Hana owns the copy.", ko: "가격 페이지는 목요일에 내요. 문구는 하나 님이 맡아요." }) }, receipt: "read", reactions: { them: "thumb" } },
      { id: "h5", from: "me", at: ago(now, 127), attachment: { name: L(lang, { en: "release-checklist.pdf", ko: "릴리스-체크리스트.pdf" }), sizeBytes: 482_000, kind: "file" }, receipt: "read" },
      text("h6", "them", 12, { en: "Got both. I will try it on Friday's release.", ko: "둘 다 받았어요. 금요일 릴리스에 써 볼게요." }),
      { id: "h7", from: "them", at: ago(now, 11), card: { kind: "promise", what: L(lang, { en: "Send you how the draft turned out", ko: "초안 써 본 결과 보내 드리기" }), due, from: "them" } },
    ] },
    { id: doyunPeer.id, peer: doyunPeer, readAt: ago(now, 295), messages: [
      text("d1", "them", 300, { en: "Do you have the order list for this week?", ko: "이번 주 발주 목록 정리됐어요?" }),
      { id: "d2", from: "me", at: ago(now, 290), card: { kind: "promise", what: L(lang, { en: "Send the order list", ko: "발주 목록 보내기" }), due, from: "me" }, receipt: "delivered" },
      text("d3", "them", 62, { en: "Great, I will plan the pickups around it.", ko: "좋아요, 거기에 맞춰 입고 잡을게요." }),
    ] },
    { id: sejinPeer.id, peer: sejinPeer, readAt: ago(now, 60 * 20), messages: [
      { id: "s1", from: "them", at: ago(now, 60 * 27), card: { kind: "excerpt", title: L(lang, { en: "Busan weekend plan", ko: "부산 주말 코스" }), lines: [
        { who: "me", text: L(lang, { en: "Two days in Busan, no car.", ko: "부산 이틀, 차 없이 다녀올래요." }) },
        { who: "arca", text: L(lang, { en: "Day one: Gamcheon, then Haeundae by subway.", ko: "첫날은 감천 마을, 해운대는 지하철로요." }) },
      ] } },
      text("s2", "me", 60 * 26, { en: "Saving this for the trip.", ko: "여행 갈 때 쓸게요." }, { receipt: "read", reactions: { them: "laugh" } }),
    ] },
  ];
}
