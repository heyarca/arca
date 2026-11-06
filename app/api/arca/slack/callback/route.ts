import { after, NextRequest } from "next/server";

import { completeOAuth, verifyState } from "@/lib/commitments/slack";
import { queueBackfill, runBackfills } from "@/lib/commitments/slack-sync";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 300;

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
const page = (title: string, body: string, status = 200) =>
  new Response(
    `<!doctype html><html lang="ko"><head><meta charset="utf-8" /><meta name="viewport" content="width=device-width, initial-scale=1" />
<title>${esc(title)}</title><link rel="stylesheet" href="/teams/styles.css?v=0.2.0" /></head>
<body><div class="center"><div class="card"><div class="pet" style="--s:96px"><img src="/teams/pet.png" alt="" /><i></i><i></i></div>
<h1 class="brand" style="font-size:22px">${esc(title)}</h1><p class="lede">${esc(body)}</p></div></div></body></html>`,
    { status, headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" } },
  );

/** Slack sends the person back here after they allow (or cancel) the connection. */
export async function GET(request: NextRequest) {
  const q = request.nextUrl.searchParams;
  if (q.get("error")) return page("Slack 연결을 취소했어요", "Arca for Teams로 돌아가 다시 시도할 수 있어요.", 400);
  const state = verifyState(q.get("state") ?? "");
  const code = q.get("code");
  if (!state || !code) return page("연결 링크가 만료됐어요", "Arca for Teams에서 Slack 연결을 다시 눌러 주세요.", 400);
  try {
    const { teamName } = await completeOAuth(state, code, request.nextUrl.origin);
    // Start reading history right away; the per-minute cron picks up the rest.
    const reading = await queueBackfill(state.userId, state.organizationId);
    if (reading) after(() => runBackfills(Date.now() + 270_000, state.userId));
    return page(
      "Slack이 연결됐어요",
      `${teamName ?? "Slack"} 워크스페이스와 연결했어요.${reading ? " 지난 기록을 가져오기 시작했어요." : ""} 이 창을 닫고 Arca for Teams로 돌아가세요.`,
    );
  } catch (err) {
    return page("Slack 연결에 실패했어요", err instanceof Error ? err.message : "잠시 후 다시 시도해 주세요.", 400);
  }
}
