# Evidence for porting-plan.md and README.md

Captured 2026-11-26 UTC (2026-11-27 KST). No app was built or launched. One small Swift driver was compiled with the unmodified Markdown parser file.

| File | What it is |
| --- | --- |
| `fetch-sources.py` | Re-fetches the public pages and registry records (read-only GET). |
| `source-fetch.tsv` | URL, HTTP status, byte length and SHA-256 prefix of each fetched source. The pages themselves are not committed. |
| `derive-facts.py`, `derive-facts.log` | Crate and npm versions, licences, Apple API languages and OS availability, the rusqlite FTS5 flag, the Tauri WebDriver macOS sentences. |
| `font-hangul-check.py`, `font-hangul-check.log` | Hangul code-point count of the bundled UI font files. |
| `local-facts.log` | Toolchain versions on the planning Mac; titles and merge state of PR #79, #80, #82. |
| `repo-facts.log`, `line-refs.log` | `git grep` and `git show` output at the baseline commit for the cited lines. |
| `derived-numbers.json` | Ceiling ratios, Markdown line and test counts, claim-check tally. |
| `registry-snapshot.tsv` | Version, publication time and licence of every pinned crate and npm package at the cutoff. |
| `released-crate-sources.txt` | Lines from the released `keyring` 4.2.0 and `libsqlite3-sys` 0.40.0 crates (store selection, FTS5 flag), with archive hashes. |
| `markdown-verifier-spike.swift`, `markdown-verifier-spike.log` | A small `@main` driver compiled with the unmodified Swift Markdown parser, and the log of that run. Rebuild from the repo root: `swiftc -swift-version 6 -O apps/arca/ArcaVoice/Features/Shared/MarkdownParsing.swift docs/rust-rewrite/evidence/plan/markdown-verifier-spike.swift -o /tmp/markdown-golden-spike && /tmp/markdown-golden-spike`. The only thing compiled for the plan. |
| `shared-ui-facts.txt` | String catalogs, the `L(ko, en)` resolver, accessibility labels, the pet's Reduce Motion branch and the status-glyph table at the baseline commit. |
| `check-links.py` | Checks relative links, anchors and `path:line` ranges of the two documents. |
