# Arca web and API

Run these commands from `apps/web` with the Node version specified in
[package.json](package.json):

```sh
npm ci
npm run dev
```

Visit [the demo](http://localhost:4174/arcademo) or
[the download page](http://localhost:4174/download). The former root demo
has been retired. The demo can run without provider keys.

## Local settings and data

Next.js reads `.env.local` from this directory. Use
[.env.local.example](.env.local.example) for a new setup. If you already
have a local configuration at the repository root, move it here without
overwriting another configuration. Never commit your local settings.

By default, local file storage now lives in `apps/web/data/`. To keep using
existing memories and other local records, set `ARCA_DATA_DIR` to the absolute
path of your previous data directory before starting the server. Review any
other relative paths in your settings. No files are migrated automatically.

The [database config](drizzle.config.ts) reads [the schema](lib/db/schema.ts)
and writes to [drizzle/](drizzle/). Run database tools from this directory.
Moving the app does not require applying a database migration.

## Checks

```sh
npm run typecheck
npm run lint
npm run test:transcription
npm run check:people-bootstrap
npm run build
```

With no local environment files present, run
`node scripts/check-retired-web.mjs --production` after building to check
the web routes on loopback.

## Hosting

For the Next.js project, set the Vercel **Root Directory** to `apps/web`
when adopting this layout. Keep the existing project environment and use
[vercel.json](vercel.json) for the region and scheduled routes. Run local
Vercel commands here. Confirm the scheduled routes and their authorization
before switching traffic. The [link site](../link-site/) deploys separately.
