// ARCA for Teams (web). A static shell; the app in /public/teams talks to the
// same /api routes as the desktop app, authenticated by the web session cookie.
const HTML = `<!doctype html>
<html lang="ko">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
    <meta name="robots" content="noindex" />
    <meta name="theme-color" content="#fbf8f4" />
    <title>ARCA for Teams</title>
    <link rel="icon" href="/teams/pet.png" />
    <link rel="stylesheet" href="https://cdn.jsdelivr.net/gh/orioncactus/pretendard@v1.3.9/dist/web/variable/pretendardvariable-dynamic-subset.min.css" />
    <link rel="stylesheet" href="/teams/styles.css?v=0.1.0" />
  </head>
  <body>
    <div id="root"></div>
    <script src="/teams/app.js?v=0.1.0"></script>
  </body>
</html>`;

export function GET() {
  return new Response(HTML, {
    headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", "x-robots-tag": "noindex" },
  });
}
