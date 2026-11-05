import { NextRequest } from "next/server";

import { JOIN_COOKIE, normalizeCode, orgByCode } from "@/lib/commitments/org";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

type Ctx = { params: Promise<{ code: string }> };

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

const page = (body: string) => `<!doctype html>
<html lang="ko"><head>
<meta charset="utf-8" /><meta name="viewport" content="width=device-width, initial-scale=1" /><meta name="robots" content="noindex" />
<title>ARCA for Teams 초대</title><link rel="icon" href="/teams/pet.png" />
<link rel="stylesheet" href="https://cdn.jsdelivr.net/gh/orioncactus/pretendard@v1.3.9/dist/web/variable/pretendardvariable-dynamic-subset.min.css" />
<link rel="stylesheet" href="/teams/styles.css?v=0.2.0" />
</head><body><div class="center"><div class="card invite">
<div class="pet" style="--s:104px"><img src="/teams/pet.png" alt="" /><i></i><i></i></div>
${body}
</div></div></body></html>`;

/** The link an org admin shares. Remembers the code in this browser, so signing
 *  in from the desktop app (which opens this same browser) joins the org. */
export async function GET(_request: NextRequest, ctx: Ctx) {
  const code = normalizeCode((await ctx.params).code);
  const org = await orgByCode(code);
  const headers = { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", "x-robots-tag": "noindex" };
  if (!org) {
    return new Response(page(`<h1 class="brand" style="font-size:22px">초대 링크를 확인해 주세요</h1>
      <p class="lede">이 초대 링크는 없거나 바뀌었어요. 초대한 분께 새 링크를 받아 주세요.</p>`), { status: 404, headers });
  }
  const name = esc(org.name);
  const res = new Response(
    page(`<h1 class="brand" style="font-size:24px">${name}<span> 팀에 초대받았어요</span></h1>
      <p class="lede">ARCA for Teams를 설치하고 Google로 로그인하면 바로 ${name} 팀으로 들어가요.</p>
      <div class="dl">
        <a class="btn primary" href="https://teams.heyarca.app/mac">Mac (Apple 칩)</a>
        <a class="btn" href="https://teams.heyarca.app/mac-intel">Mac (Intel)</a>
        <a class="btn" href="https://teams.heyarca.app/windows">Windows</a>
      </div>
      <p class="hint">앱에서 로그인할 때 다른 브라우저가 열리면, 앱의 프로필 › 팀에서 초대 코드 <b class="code">${esc(code)}</b> 를 입력해 주세요.</p>
      <a class="link" href="/api/arca/auth/google?flow=teams&amp;join=${encodeURIComponent(code)}">설치 없이 웹에서 바로 시작하기</a>`),
    { headers },
  );
  // 30 days: long enough to install the app and sign in later.
  res.headers.append("set-cookie", `${JOIN_COOKIE}=${code}; Path=/; Max-Age=2592000; HttpOnly; SameSite=Lax${process.env.VERCEL_ENV === "production" ? "; Secure" : ""}`);
  return res;
}
