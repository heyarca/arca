import { NextRequest } from "next/server";

import { orgInfo } from "@/lib/commitments/org";
import { registrationLink, redeemRegistrationLink } from "@/lib/commitments/slack";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

type Ctx = { params: Promise<{ token: string }> };

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
const page = (title: string, body: string, status = 200) =>
  new Response(
    `<!doctype html><html lang="ko"><head><meta charset="utf-8" /><meta name="viewport" content="width=device-width, initial-scale=1" /><meta name="robots" content="noindex" />
<title>${esc(title)}</title><link rel="stylesheet" href="/teams/styles.css?v=0.2.2" /></head>
<body><div class="center"><div class="card onboard"><div class="pet" style="--s:72px"><img src="/teams/pet.png" alt="" /><i></i><i></i></div>
<h1>${esc(title)}</h1>${body}</div></div></body></html>`,
    { status, headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", "x-robots-tag": "noindex", "referrer-policy": "no-referrer" } },
  );

const gone = () => page("이 링크는 쓸 수 없어요", `<p>이미 사용했거나 24시간이 지났어요. 링크를 보낸 분께 새 링크를 받아 주세요.</p>`, 410);

/** One-time form: the Slack app owner pastes the app's credentials. Nothing is ever shown back. */
export async function GET(_req: NextRequest, ctx: Ctx) {
  const link = await registrationLink((await ctx.params).token);
  if (!link) return gone();
  const target = link.kind === "distributed" ? "ARCA for Teams (배포용)" : esc((await orgInfo(link.organizationId!))?.name ?? "팀");
  return page(
    `${target} Slack 앱 등록`,
    `<p>Slack 앱 설정 페이지의 Basic Information › App Credentials에 있는 값 세 개를 붙여 넣어 주세요. 저장하면 암호화되고, 이 링크는 바로 사용할 수 없게 돼요.</p>
     <form method="post" style="display:grid;gap:12px">
       <div class="field"><label for="c">Client ID</label><input class="input" id="c" name="clientId" required autocomplete="off" pattern="\\d+\\.\\d+" /></div>
       <div class="field"><label for="s">Client Secret</label><input class="input" id="s" name="clientSecret" type="password" required autocomplete="off" /></div>
       <div class="field"><label for="g">Signing Secret</label><input class="input" id="g" name="signingSecret" type="password" required autocomplete="off" /></div>
       ${link.kind === "org" ? `<div class="field"><label for="b">Bot User OAuth Token (xoxb-로 시작, OAuth &amp; Permissions 페이지)</label><input class="input" id="b" name="botToken" type="password" autocomplete="off" /></div>` : ""}
       <button class="btn primary">등록</button>
     </form>
     <p class="hint">만료: ${link.expiresAt.toLocaleString("ko-KR", { timeZone: "Asia/Seoul" })}</p>`,
  );
}

export async function POST(req: NextRequest, ctx: Ctx) {
  const token = (await ctx.params).token;
  const form = await req.formData().catch(() => null);
  const clientId = String(form?.get("clientId") ?? "").trim();
  const clientSecret = String(form?.get("clientSecret") ?? "").trim();
  const signingSecret = String(form?.get("signingSecret") ?? "").trim();
  const botToken = String(form?.get("botToken") ?? "").trim() || null;
  if (!/^\d+\.\d+$/.test(clientId) || !/^[0-9a-f]{20,64}$/i.test(clientSecret) || !/^[0-9a-f]{20,64}$/i.test(signingSecret) || (botToken && !/^xoxb-[A-Za-z0-9-]+$/.test(botToken))) {
    return page("값을 확인해 주세요", `<p>Client ID는 숫자.숫자 형식이고, 두 Secret은 영문·숫자 조합, 봇 토큰은 xoxb-로 시작해요. 뒤로 가서 다시 붙여 넣어 주세요.</p>`, 400);
  }
  if (!(await redeemRegistrationLink(token, { clientId, clientSecret, signingSecret, botToken }))) return gone();
  return page("등록됐어요", `<p>Slack 앱 정보를 안전하게 저장했어요. 이 창은 닫아도 돼요.</p>`);
}
