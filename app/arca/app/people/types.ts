// Shapes returned by /api/brain/people/* (lib/people/store.ts). Kept here
// rather than imported so client bundles never pull in the DB layer.

export type PersonSummary = {
  id: string;
  slug: string;
  name: string;
  company: string | null;
  role: string | null;
  photoUrl: string | null;
  avatar: number | null;
  emails: string[];
  phones: string[];
  recordingConsent: boolean | null;
  firstMetAt: string | null;
  lastMetAt: string | null;
  encounterCount: number;
  lastPlace: string | null;
  verified: boolean;
};

export type HeardOf = { slug: string; title: string; summary: string; updatedAt: string };

export type Encounter = {
  id: string;
  at: string;
  place: string | null;
  placeLabel: string | null;
  lat: number | null;
  lng: number | null;
  via: string;
  source: string;
  recordingConsent: boolean | null;
  note: string | null;
};

export type CommitmentLite = { id: string; title: string; status: string; due: string | null; counterpart: string | null; createdAt: string };

export type Suggestion = { personId: string; name: string; slug: string; company: string | null; reason: "name" };

export type PersonDetail = {
  person: PersonSummary & { bio: string | null; links: string[]; socials: Record<string, string> | null; mergedInto: string | null };
  identities: { kind: string; value: string }[];
  encounters: Encounter[];
  page: { slug: string; title: string; summary: string; body: string; edges: string[]; updatedAt: string } | null;
  entries: { id: string; text: string; kind: string; source: string; createdAt: string }[];
  commitments: { open: CommitmentLite[]; proposed: CommitmentLite[]; closed: CommitmentLite[] };
  suggestions: Suggestion[];
};

export const VIA_KO: Record<string, string> = {
  ring: "링 탭",
  card: "카드",
  qr: "QR",
  link: "링크",
  meeting: "회의",
  chat: "채팅",
  manual: "직접 입력",
};

export function fmtDate(iso: string | null): string {
  if (!iso) return "—";
  return new Date(iso).toLocaleString("ko-KR", { timeZone: "Asia/Seoul", year: "numeric", month: "short", day: "numeric" });
}

export function fmtDateTime(iso: string): string {
  return new Date(iso).toLocaleString("ko-KR", {
    timeZone: "Asia/Seoul",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function consentLabel(c: boolean | null): string {
  return c === true ? "기억해도 돼요" : c === false ? "기억하지 말아요" : "아직 안 물어봄";
}

/** "+82 10-1234-5678" from the stored "821012345678". */
export function fmtPhone(digits: string): string {
  if (digits.startsWith("82") && digits.length >= 11) {
    const local = `0${digits.slice(2)}`;
    return local.replace(/^(\d{3})(\d{3,4})(\d{4})$/, "$1-$2-$3");
  }
  return `+${digits}`;
}
