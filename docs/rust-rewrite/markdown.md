# Markdown for Arca desktop

## Summary

Use a dedicated `desktop/packages/markdown` package. Start with micromark + mdast and GFM, then project to an Arca-owned, source-mapped AST and render it with React. Keep Markdown as inert data across the WebView boundary. Do not bring a second parser, a Markdown-to-HTML renderer, or syntax highlighting into the initial desktop bundle.

The Swift parser is the baseline for existing Arca content, not a full GFM implementation. Retain the documented Arca behavior with named compatibility fixtures. In conflicts, distinguish what users rely on from an implementation detail or parser bug. Record any accepted difference before P1 ships.

**Highlight contract:** expose Markdown source spans locally, but **store UTF-8 ranges in Harness v3's canonical plain text**, not in the markup. PR #82 says this explicitly ([contract](../architecture/v3/RELATIONSHIP-OS.md#highlight-to-memory), `docs/architecture/v3/RELATIONSHIP-OS.md:103–122`). There must be no implicit conversion between the two types.

## Requirements

Repo paths and line numbers in this section refer to `553394c8`. `MarkdownParsing.swift` and `ArcaMarkdown.swift` below are in `apps/arca/ArcaVoice/Features/Shared/`. `MarkdownParsingTests.swift` is in `apps/arca/MarkdownTests/`.

| Area | Desktop behavior |
| --- | --- |
| Prose and headings | Preserve authored soft and hard line breaks in chat and notes. Support ATX and Setext headings, quotes, lists and fenced code. Protect code and literal math from heading/table detection. Classify legacy standalone bold headings separately from standard GFM (`MarkdownParsingTests.swift:73–158,449–473,582–610`). |
| Inline | Support links/references, emphasis, strike, code, escapes and GFM autolinks. Carry over the narrow Korean punctuation-before-Hangul bold repair, without changing link destinations, code or author whitespace. Keep math source literal, including delimiters; do not typeset it in P1. Bare HTTPS and email, angle autolinks, and bare `www` are part of the Foundation baseline demonstrated by the [native Swift probe](./evidence/markdown/swift-probe/markdown-probe.log), which also shows bare `www` becomes HTTP (`MarkdownParsing.swift:3–40,112–170,232–276`; `MarkdownParsingTests.swift:8–70,397–422`). |
| Read-only tasks | Support unordered and ordered task rows, start values, content-column/tab-aware nesting, continuation paragraphs and nested fences/tables. Preserve source text when the Arca nesting cap is reached. A checked row is presentation data, never a write. Keep escaped/code markers literal (`MarkdownParsing.swift:367–401`; `MarkdownParsingTests.swift:254–395`). |
| Pipe tables | One-column tables, alignment, escaped pipes, ragged streamed rows, safe inline cell content and row-major reading order. Wrap cell text; scroll inside the bubble with equal-width columns and a text-size-responsive minimum. Swift uses a 100-point scaled minimum per column. Test adjacent prose and consecutive tables without a blank line: Swift deliberately recognizes these even where GFM does not (`MarkdownParsingTests.swift:109–116,475–579`; `ArcaMarkdown.swift:185–265`). |
| Code | Keep the selectable code payload, info label and exact copy semantics; source positions must exist for code as well as prose. Scroll long lines inside the card; no syntax highlighting in P1 (`ArcaMarkdown.swift:285–340`). Decide separately whether copied fenced code includes the terminal newline (Swift omits the structural fence newline). |
| Compact and search | Project from the same AST; show visible table cells, code and link labels in source order. No hidden link targets or generated markup in the search index. Keep compact previews noninteractive in rows with their own action. Keep query folding outside the parser and pin the difference between visible text and generated preview decorations (`MarkdownParsing.swift:58–110,279–342`; `MarkdownParsingTests.swift:160–251,559–579`). |
| Trust boundaries | Display HTML literally or omit it according to the explicit renderer rule below. Never interpret it as DOM. No unapproved schemes or remote image loads. Native opener handles validated external links; internal links resolve to typed app routes, not arbitrary URLs. |
| Accessibility | Real heading/list/table semantics, column headers, ordered starts, readable noninteractive checkbox state, accessible copy and scroll controls, keyboard/focus access, and selectable text. Ensure annotations have accessible names and are not color-only. Test at increased text size in WKWebView with VoiceOver. |
| Streaming and long threads | Avoid replacing completed DOM or moving the scroll anchor as chunks arrive. Allow local reclassification of an unfinished tail. Parse a saved revision once; confirm from timing, allocation and actual scroll/VoiceOver behavior on long threads. |
| Highlights | Pick a grapheme-bounded selection within one committed message/revision. Convert DOM UTF-16 offsets to typed canonical UTF-8 spans; separately map to Markdown source when needed. Render stored annotations at their verified range without injecting HTML or reinterpreting their quote. |

Start from the shared Swift renderer, not the partial `apps/arca/ArcaMax/Cards.swift:5–61` parser. The root Next.js dashboard has no Markdown rendering dependency to reuse (`package.json:27–51`, `app/arcademo/page.tsx:171`). The transcript is literal, and explicit Markdown export copies source; neither is a rendering variant (`apps/arca/ArcaVoice/Features/Sessions/SessionDetailView.swift:1489–1500`, `apps/arca/ArcaVoice/Features/Shared/ArcaClipboard.swift:82–145`).

## Candidates (evidence)

Versions and licenses are the pinned spike versions, not version ranges. Release activity is a maintenance signal, not a support guarantee. Claims in the table are upstream claims; the local parity spike does not certify CommonMark or GFM conformance. No candidate's HTML or default URL policy is the Arca security boundary.

| Candidate | Upstream evidence and maintenance signal | HTML and source positions |
| --- | --- | --- |
| **micromark 4.0.3 + mdast-util-from-markdown 2.1.0**, MIT; GFM syntax 3.0.0 + tree 3.1.0, MIT | [micromark tagged source/README](https://github.com/micromark/micromark/tree/4aec52013e73e8b33d07dc6a55de7a2ff9fcf64e) claims CommonMark compliance and exposes tokenizer syntax and HTML extensions. [mdast adapter](https://github.com/syntax-tree/mdast-util-from-markdown/tree/afe9516d97683e51974694f944a799a915a242c0) exposes AST extensions. [GFM syntax](https://www.npmjs.com/package/micromark-extension-gfm/v/3.0.0) + [GFM tree](https://www.npmjs.com/package/mdast-util-gfm/v/3.1.0) add tables, tasks, strike and literal autolinks. Core and adapter package releases landed in September and October 2026. | HTML is inert only when the renderer treats mdast `html` as data. The separate micromark HTML compiler is safe by default for untrusted HTML if dangerous options stay off; do not use it. Token lengths and [unist positions](https://github.com/syntax-tree/unist#point) give 0-based offsets measured in JS UTF-16 code units (half-open), plus lines and columns; see [tokenizer](https://github.com/micromark/micromark/blob/4aec52013e73e8b33d07dc6a55de7a2ff9fcf64e/packages/micromark/dev/lib/create-tokenizer.js). Build explicit UTF-8 and text maps. |
| **react-markdown 10.1.0**, MIT; **remark-parse 11.0.0 + remark-gfm 4.0.1**, MIT | [Pinned react-markdown](https://github.com/remarkjs/react-markdown/tree/44d2e4a44b37461ab7778d6870c1a9eb36393ad2) is a unified/remark/rehype pipeline with React element overrides. [remark-parse](https://www.npmjs.com/package/remark-parse/v/11.0.0) uses micromark through mdast. [remark-gfm](https://www.npmjs.com/package/remark-gfm/v/4.0.1) adds GFM. This react-markdown release dates to March 2025; its parser family overlaps the direct stack. | Defaults to escaping raw HTML; `skipHtml` drops it, `rehype-raw` changes the policy. mdast has the same JS offsets as the direct stack. HAST transforms and React rendering alone do not give exact leaf-to-source maps; we would still need a custom semantic/mapping layer. |
| **markdown-it 15.0.3**, MIT; task plugin **2.1.1**, ISC | [Pinned upstream](https://github.com/markdown-it/markdown-it/tree/a8c00d474ec9b304fad9b71c16d6fa8b4909279e) follows CommonMark and adds extensions via configurable rules/plugins; default preset includes tables and strike, `linkify` is an option. Not a full GFM claim. Core package release October 2026; the [tested checklist plugin](https://www.npmjs.com/package/markdown-it-task-lists/v/2.1.1) release is from March 2018. | Disable `html` (default). The task plugin generates HTML checkbox tokens; those would need replacing with typed nodes. The [Token API](https://markdown-it.github.io/markdown-it/#Token) exposes optional 0-based line maps, not complete leaf offsets. Fast in this spike, but use of its renderer or more plugins would not solve exact range mapping. |
| **markdown-rs (`markdown`) 1.0.0**, MIT | [Published source README](https://github.com/wooorm/markdown-rs/tree/1506572f9b406431402928f3a8b3df0b4ae2d8f5) claims complete CommonMark and GFM compliance. [`ParseOptions::gfm`](https://docs.rs/markdown/1.0.0/markdown/struct.ParseOptions.html) and construct options control built-in extensions. The [published crate](https://crates.io/crates/markdown/1.0.0) dates to April 2025; current maintainer commitment is unverified. | HTML AST nodes are still present; escape as text. Its separate compiler has dangerous HTML/protocol switches, off by default. Despite the `Point` doc's “character” wording, [published `Location`](https://github.com/wooorm/markdown-rs/blob/1506572f9b406431402928f3a8b3df0b4ae2d8f5/src/util/location.rs) passes the original byte index to `Point`; AST end points are exclusive. Closest native follow-up to the direct JS parser's tree. |
| **Comrak 1.2.0**, BSD-2-Clause | [Published source README](https://github.com/kivikakk/comrak/tree/d9cf1705672f5a34e959a8db7c388a998c5d1b6b) claims CommonMark 0.31.2 compliance and shows a passing pinned cmark-gfm corpus as upstream evidence. Its extensions section says four of the five spec extensions, no separate tagfilter. [`Options::extension`](https://docs.rs/comrak/1.2.0/comrak/struct.Options.html) controls features. The [published version](https://crates.io/crates/comrak/1.2.0) dates to November 2026. | AST retains HTML. Safe HTML rendering omits raw HTML unless opted in; escape option is separate. [`Sourcepos`](https://docs.rs/comrak/1.2.0/comrak/nodes/struct.Sourcepos.html) is 1-based line/column, inclusive end. Columns are UTF-8 bytes by default ([published node source](https://github.com/kivikakk/comrak/blob/d9cf1705672f5a34e959a8db7c388a998c5d1b6b/src/nodes.rs)); do not convert without checking tab and newline edge cases. |
| **pulldown-cmark 0.13.6**, MIT | [Published README](https://github.com/pulldown-cmark/pulldown-cmark/tree/014b61d38d235f382935bb676bab872b7680afa2/pulldown-cmark) targets CommonMark compliance and lists GFM tables/tasks/strike, with explicit [`Options`](https://docs.rs/pulldown-cmark/0.13.6/pulldown_cmark/struct.Options.html) flags. `ENABLE_GFM` is not all GFM features; full bare-autolink parity is unverified. The [published crate](https://crates.io/crates/pulldown-cmark/0.13.6) dates to October 2026. | Pull events include raw HTML; the [HTML writer source](https://github.com/pulldown-cmark/pulldown-cmark/blob/014b61d38d235f382935bb676bab872b7680afa2/pulldown-cmark/src/html.rs) writes those events. Never expose that writer to untrusted Markdown. [`into_offset_iter()`](https://docs.rs/pulldown-cmark/0.13.6/pulldown_cmark/struct.OffsetIter.html) produces 0-based half-open UTF-8 byte ranges for events. Arca would need to construct a stable typed tree and its text mappings. |

Rust WASM compilation is verified in Node for all three below, not in Tauri. Native linking and generated UniFFI bindings for this package on iOS or ARCA-Max are **Unverified**. `react-markdown` and the lower-level direct stack share a tokenizer family; their matching parity scores are not independent evidence.

## Spike results

### What the spike measures

- All **48 of 48** XCTest methods passed against unmodified `MarkdownParsing.swift` and unchanged test sources, copied byte-for-byte into a scratch SwiftPM macOS test target. A second test run passed with capture hooks in the *test copy* and the original parser unchanged. This is a parser check, not a launch of the Swift app or its Xcode scheme.
- The second run produced **184 distinct (test, source) fixture cases** across the 48 methods, including dynamic stream prefixes, performance inputs and search sources. Add **8 synthetic adversarial cases**. Some XCTest inputs exercise only inline, search or helper code; the normalized comparison deliberately block-parses those strings too. The comparison includes block type, heading level, list start/order/children/task state, table column count, alignment and row count. It excludes content-level details, quote nesting, inline styles, URL behavior and geometry. At least one configuration differs in **30 of 184 XCTest cases** and **2 of 8 adversarial cases**: **32 of 192 cases** from **31 distinct source strings**. The [25 / 4 / 3 classification counts](./evidence/markdown/spike-summary.md) count cases, not distinct defects.
- Parse timing used one synthetic **2,000-line / 35,200 UTF-8 byte** assistant message in Node 26.5.0 on Apple M1 Max, 64 GB, macOS 26.2 (25C56). It mixes Hangul, ordered checklist items, a nested list, tables, fenced TypeScript and quotes. After **15 warmups** per parser, time **50** synchronous iterations per parser with rotating candidate order. No WebView, React render, worker IPC, initialization or I/O inside the timed interval. The JS paths build parser-native trees/tokens; the Rust paths include WASM string conversion and projection/serialization of a *block shape*, not a complete AST with spans. Treat Rust timing as a separate adapter signal, not an end-to-end speedup claim.

### Measurements

| Pinned configuration | JS minified / gzip (bytes) | WASM payload (bytes) | Node parse/adapter median / p95 (ms) | XCTest case agreement | Adversarial case agreement |
| --- | ---: | ---: | ---: | ---: | ---: |
| Direct micromark/mdast + GFM | 83,543 / 23,768 | — | 42.37 / 51.62 | 156 / 184 | 6 / 8 |
| react-markdown + remark-gfm | 166,474 / 50,539 | — | 42.61 / 52.51 | 156 / 184 | 6 / 8 |
| markdown-it + task plugin | 102,079 / 42,002 | — | 4.58 / 8.39 | 155 / 184 | 7 / 8 |
| markdown-rs | — | 323,249 | 14.09 / 15.14 | 156 / 184 | 6 / 8 |
| Comrak | — | 377,910 | 1.59 / 1.85 | 155 / 184 | 6 / 8 |
| pulldown-cmark | — | 204,892 | 0.85 / 0.94 | 155 / 184 | 6 / 8 |

Bundle size measures incremental browser ESM with React external (already a desktop dependency), esbuild minification and gzip level 9; native parser WASM numbers are raw stripped `.wasm` after `wasm-bindgen`, without the generated JS glue, and are not comparable to the gzip column. The react-markdown size includes its renderer and GFM plugin. Its parse timing and shape use the same remark-parse/remark-gfm path, **not** the downstream rehype/React step. Three configurations each match **156 of 184 XCTest cases**; direct micromark/mdast and remark/GFM share a parser family.

### What changes the decision

1. **Do not copy a stock parser's output directly.** Raw shape differences include Swift's intentional list boundaries, literal math, legacy bold headings and adjacent tables, plus its CRLF bugs. Keep explicit compatibility fixtures. For CRLF, separate parsing normalization from original byte spans. The [native Swift probe](./evidence/markdown/swift-probe/markdown-probe.log) also shows CR leakage in heading/list text and a closing fence left in the code payload, which a shape-only result cannot detect.
2. **Inline parity is independent.** The escaped-pipe adversarial table's block shape agrees and both JS probes keep `foo|bar` inside inline code. The unescaped pipe within a code span in the Swift table test is different: Swift preserves that span as one cell, while direct mdast and markdown-it did not recover the same code spans with the same outer table shape. Add cell-text and inline token assertions, not only dimensions.
3. **Parser matching is not sanitization.** Direct mdast retains raw HTML nodes and decoded unsafe link destinations. With HTML disabled, markdown-it does not create HTML nodes from raw input, but still retains a protocol-relative link, the unapproved app scheme and image destinations in the probe. Swift strips image URLs and keeps only authorized schemes. These are parser observations; browser load/navigation and native opener behavior remain unverified.
4. **UTF-16 is not a source byte range.** The direct mdast probe parses `한😀 **기억**` followed by CRLF and Korean prose. `strong` is **[4, 10)** in JS source code units, **[8, 18)** in original UTF-8 bytes. This is a markup node range, not the user’s selection or a canonical range.
5. **Keep highlighting out of P1.** [Shiki 4.6.0](https://www.npmjs.com/package/shiki/v/4.6.0) with its JavaScript regex engine, two grammars (JavaScript and TypeScript) and one theme added **533,758 minified / 87,773 gzip bytes** as a standalone entry in this setup. That limited setup is larger over gzip than the selected parser entry. If added later, lazy-load supported languages/themes, cache tokens by payload and language, and use typed spans that preserve code selection and copy. Verify actual packaged chunks and syntax-highlight latency first.

The micromark/mdast entry is the smallest measured JS path and provides AST node positions with a GFM AST without paying for a React/HTML renderer. Its long-message parse cost makes synchronous reparsing per tiny chunk the wrong P2 default. Comrak and pulldown-cmark are useful performance follow-ups, not drop-in replacements. Markdown-rs is the closest native follow-up in measured shape and API; benchmark a full source-mapped AST and the actual WKWebView/native boundary before choosing it.

## Recommendation

### Package layout and API

Use one package in the new root folder. `./core` is runtime-neutral TypeScript for parsing, projections and mapping data. It does not import DOM or React types and can run in a worker or contract test. The browser entry `./react` owns React hooks, renderers and the DOM `Selection`/`Range` adapters. Keep Tauri IPC in the desktop app, not in the package.

```text
desktop/
  packages/markdown/       # ./core and ./react exports
  fixtures/markdown/       # shared input, expected semantics, named exceptions
  tools/markdown-golden/   # dump/check Swift baseline without modifying the parser
```

```ts
// ./core — byte spans are branded, 0-based and half-open.
parse(source: string, options: { profile: "arca" | "gfm" }): MarkdownDocument
toPlainText(document: MarkdownDocument, purpose: "compact" | "search"): string
projectCanonical(document: MarkdownDocument, key: ProjectionKey): CanonicalProjection
bindCanonical(projection: CanonicalProjection, expected: CanonicalRevision): CanonicalMapping | null

// ./react — browser adapters and rendering
render(document: MarkdownDocument, variant: "chat" | "wiki" | "compact", hooks: RenderHooks): ReactNode
selectionToSpan(selection: Selection, mapping: CanonicalMapping): CanonicalSpan | null
spanToRanges(span: CanonicalSpan, mapping: CanonicalMapping): readonly Range[] | null
selectionToMarkdownSpan(selection: Selection, document: MarkdownDocument): MarkdownSourceSpan | null
```

`MarkdownDocument` includes typed nodes, Markdown source spans, projected text runs and their mappings. The app supplies a `ProjectionKey` with profile, collection, thread, message, source revision and projection version. `bindCanonical` compares the whole key against the authoritative record, then checks exact canonical text equality. Equal text from a different revision or profile does not bind. Use source-aware segments for entities, escapes, line endings, inline code normalization and Korean repair. Coarse AST positions alone cannot recover interior offsets. Render with actual text nodes and typed elements, not HTML. Store authored source unchanged. Do not use `innerText` or HTML serialization as the source of any persisted coordinate.

Full/Chat and Paper/Wiki use the same AST. Full/Chat is bubble-width and preserves user/model line breaks. Paper changes heading/outline and code styling; current Swift Paper/Wiki omits the code header and Copy (`apps/arca/ArcaVoice/DesignSystem/ArcaTheme.swift:326–473`). Route link decisions through the same policy. Keep plain transcript and explicit Markdown-source export outside these variants. Compact projects visible text with spaces, task state and list ordinals without invisible destinations. Search uses explicit visible text projection; it does not index compact decorations or affect canonical spans. All variants consume a view-specific projection without reparsing. Canonical highlight text is neither compact nor search text; agree one versioned canonical serialization with Harness v3, shared by every platform. Verify it against the server’s canonical text for that revision before mapping a selection.

### Compatibility layer

Treat the original source, parser output, and renderer as different layers:

1. Keep the original source with its revision. Index line endings and scalar boundaries once. If a grammar adapter needs a normalized input view, carry the mapping to original bytes; never normalize the persisted source. Test UTF-8 spans around CRLF, tabs, escapes, entities and emoji.
2. Configure the base CommonMark/GFM parser with pinned extensions. Prefer a small explicit syntax extension where precedence matters (literal math; a table cell pipe shield), rather than rewriting a document with global regular expressions. Use an AST transform only when it has enough information to preserve source spans and semantics (legacy standalone bold H3 or bounded list presentation). If a rule needs a new parser fork, stop and review its compatibility value before adding it.
3. Scope the Hangul repair to the closing strong delimiter preceded by punctuation and followed by Hangul, with code, escapes, destinations, references and HTML contexts protected. Use a source-aware token rule or an index-mapped local repair. Never recover spans by counting inserted characters in the DOM; never retain sentinel text after parsing.
4. Table compatibility must distinguish three inputs: delimiter row not yet valid, table confirmed with no complete body row, and a ragged row that is still growing. Once a table is valid, allocate columns from its header, ignore surplus cells for display, and use explicit semantics for empty cells. Both full and compact views consume the same cell sequence.
5. Arca overrides are not additions to CommonMark/GFM conformance results. A named fixture records each precedence rule or deviation. Refuse silent drift when a library upgrade changes either the standard profile or Arca's visible output.

### Rendering and localization

- Select/copy the rendered text normally. Full code Copy can write only the declared payload and only on explicit user action; rendering never invokes the clipboard. Original Markdown export and literal transcript copy bypass the renderer. Keep code controls outside selection provenance. In Paper/Wiki, styled code need not gain a Copy header.
- Keep ordered tasks as ordered lists with a start number and accessible checked/unchecked state; do not create an editable checkbox or claim it toggles. Give a wide table a focusable overflow region only when needed. Use real table headers and preserve logical row/column order at zoom. Use bilingual UI labels for controls, not translated Markdown content.
- Host content controls typography, contrast, text size and light/dark colors, including Paper and separate user/assistant bubble ink. The package owns semantic markup and scroll behavior; it does not become the source of app design tokens or clipboard permissions.

### One grammar contract across clients

- **P1:** the checked-in GFM version, Arca overrides, URL rules, projection rules, and fixture expectations form the portable contract. Treat CRLF as LF in syntax recognition while preserving original input bytes and offsets; keep a CRLF-aware map through normalization. Do not reproduce Swift’s Setext/fence/CR bugs. Start with golden cases from the unmodified Swift parser and add reviewed expectation overrides when Arca intentionally changes behavior. Run standards fixtures through the base `gfm` profile; run compatibility and security fixtures through `arca`. Do not keep a second handwritten desktop grammar or let each surface define its own policy.
- **P2:** add a separately versioned canonical mapping contract with Harness v3. Fixtures lock input Markdown, stored canonical text, valid/rejected byte ranges and annotation behavior. Swift continues its parser; golden files protect the common cases while surfaces migrate. P2 proves mapping and annotation rendering with a service test double. The live service wiring remains in P4 of the [porting plan](./porting-plan.md#p4-device-data-sync-import-brain-replica-connectors).
- **After P2:** before a shared native parser is enabled for iOS or ARCA-Max, reproduce the desktop contract with a Rust implementation and the same fixtures, prove source/selection maps in Swift and WKWebView, and validate binary size, startup and security. If those gates pass, one Rust crate (`desktop/crates/arca-markdown`) becomes the parser behind UniFFI in Swift and a benchmarked desktop bridge or WASM path; the SwiftUI renderer stays native. Replace the JS parser at that cutover rather than maintaining two forever. Until then do not claim a shared native parser. [UniFFI user guide](https://mozilla.github.io/uniffi-rs/latest/).

## Security

- Treat the transcript, documents, references, language info strings, annotation quotes and all URLs as untrusted. Render only allowlisted AST node types to React elements. HTML nodes become escaped text (including comments) for Arca compatibility; if an unsupported extension cannot project safely, render its source as text. No `dangerouslySetInnerHTML`, raw HTML plugin, element IDs from unsanitized content, iframe, script, SVG or remote media. Image alt text is inert. Keep this true even after syntax highlighting is added.
- Validate links after entity/reference decoding, at the React boundary and again in the Rust native opener command. Accept absolute `https:` and `http:` with a valid host and no credentials; allow `mailto:` only with a single valid address and no query/headers initially. Reject unknown schemes, controls, `javascript:`, `data:`, `file:`, protocol-relative URLs and unclassified relative URLs. Keep rejected labels readable. Construct valid internal routes from typed application IDs or document references and authorize them for the active profile; never pass an app route to the OS opener. Render validated Harness `sourceLink` and `arca-memory://` links only when they come from typed, access-checked application data, not by widening the Markdown URL allowlist (`docs/architecture/v3/ARCHITECTURE.md:82`; `apps/arca/ArcaVoice/Features/Brain/MacMemoryPane.swift:282–302`). Exact Markdown wiki syntax is a product decision.
- Run desktop external URLs through [Tauri v2 opener](https://v2.tauri.app/plugin/opener/)'s Rust API (`OpenerExt`); expose only the validating Arca command to the WebView, not the plugin's generic open commands. Scope [Tauri capabilities](https://v2.tauri.app/security/capabilities/) to local app UI. Do not grant broad opener, file, or shell permissions. Block unapproved WebView navigations and new windows at the native boundary as a separate control ([`on_navigation` / `on_new_window`](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html)). Assert that keyboard, modifier clicks, context menus and middle-clicks cannot bypass it.
### Fail-closed packaged-app gate (P1)

- Inspect the effective [CSP](https://v2.tauri.app/security/csp/) in the packaged WebView, not only the Tauri config file. Require bundled scripts and no dynamic script evaluation or WASM allowance. Inspect `script-src`, `img-src`, `connect-src`, `frame-src`, `object-src`, `base-uri`, and applicable overrides and fallbacks (including `script-src-elem` and `script-src-attr`). Permit only the local asset or IPC origins needed by each directive; disallow frames, objects and base URL overrides. Compare the Markdown window's **effective** capabilities with an allowlist. An unreadable policy or an unexpected grant fails the gate.
- Run the corpus in that window with network/navigation interception and a native observer **after the real Rust URL validator**, before OS dispatch. Assert no untrusted requests, no WebView navigation, zero privileged invokes on render, and zero opener calls for rejected URLs even when the test calls the validating command directly. Also check the generic opener and clipboard-read commands return permission-denied in that window. In a recording clipboard backend, render leaves the initial synthetic value unchanged; one explicit Copy writes exactly one expected payload. No system clipboard, real navigation or external sites are used.
- Controls: one explicitly clicked allowed synthetic link reaches the observer exactly once; a valid local asset loads. Use separate disposable controls that grant a forbidden capability and permit a forbidden resource. The capability check must catch the grant, and the intercepted resource check must catch the widened policy. Never ship the weakened configuration. Keep malformed markup, entity/mixed-case schemes, encoded controls, HTML/SVG attributes and remote images in the negative corpus.

## Streaming and performance

- Swift currently appends SSE text per delta, can reparse each prefix, and replaces the result with cleaned final text (`apps/arca/ArcaVoice/Features/Chat/ChatSession.swift:419–454,490–548`). For desktop, append to one draft per message. Coalesce parse work, isolate the active message from committed history, and never enqueue a job per token. Bound outstanding work to one in-flight parse and one replaceable latest input per active draft; discard superseded results. Full reparse of the active draft is acceptable only if the packaged gate passes. Reuse stable prefix keys where dependencies permit.
- A new underline or delimiter may reclassify the open paragraph/table candidate. Preserve the table shell, column allocations and horizontal scroll origin when a confirmed table grows. Open fences remain code. Do not inject placeholders into stored Markdown. Reference definitions may change earlier display: invalidate dependents or defer their resolution. Flush the complete final revision; assert it matches a fresh parse of the saved source even when a superseded result arrives later.
- Preserve selection and the user's scroll anchor; pin to bottom only when following output. Do not persist highlight spans from incomplete content. Local tail height may change when it becomes a valid table, heading or fence. If history windowing is needed, preserve reading order, find, copy and selection within mounted content.
- **P1 baseline and D9:** on the planning Mac (Apple M1 Max, 64 GB, macOS 26.2), record a packaged arm64 release trace with a populated thread and the same long fixture loaded. Fix the workload, same input target in both builds, p95 input-to-next-paint method and permitted scroll-anchor displacement through [D9](./porting-plan.md#7-decisions-needed) before P2 sign-off. Record the accepted numeric thresholds with the baseline. Do not derive them from the Node timing above.
- **P2 pass/fail:** stream the long fixture in that populated thread using both one-character and representative network chunks. Type and browse history while it streams. Require the approved input-to-paint and scroll-anchor thresholds, bounded outstanding parse jobs and a correct final flush. If any gate fails, coalesce or drop superseded work, offload or limit parse work, or record a measured exception that the owner accepts before sign-off. Record the packaged frame/memory trace with the result.

## Highlights and selection

1. Keep **three coordinate spaces** distinct: authored Markdown UTF-8 for AST/provenance, rendered DOM UTF-16 for text-node offsets, and Harness v3 canonical plain-text UTF-8 for persistence. Scope annotation caches and mapping to profile, collection, thread, message, source revision and projection version. Bind only to that final revision and exact authoritative text. Without a verified map, allow ordinary text copy but not highlight persistence. Do not use compact/search text or normalize canonical text after positions are assigned.
2. Associate leaf runs with monotonic byte maps. Entities, escapes, CRLF and normalized code spaces can occupy different spans in rendered versus source text. Skip decorative controls and use agreed canonical separators. Snap to grapheme boundaries (e.g. [`Intl.Segmenter`](https://tc39.es/ecma402/#sec-intl-segmenter-constructor) in web and Swift `Character`) and reject ambiguity. Test Hangul, Jamo, NFD, astral characters and ZWJ sequences. For the repeated-quote fixture, render `**기**억 / 😀 **기**억` as `기억 / 😀 기억`. Select only the second `기억`, spanning a bold and a plain DOM run. Independently require canonical UTF-8 **[14, 20)** and inverse-map to the second occurrence. A round trip and quote match alone could wrongly accept the first occurrence.
3. Send the [gesture envelope](../architecture/v3/RELATIONSHIP-OS.md#api와-추가-저장-레코드): `kind: highlight`, stable `commandId`, `collectionId`, action and mapping version, plus `target` with thread, message, source revision, UTF-8 start/end and the exact quote. Bind the pending response to the authenticated request and verify the confirmed receipt, including its `gestureId`, `acceptedSeq` and status, against the pending command, collection, action and target. Do not assume the response echoes the request fields. On lost reply, resolve the receipt for `(user, origin, commandId)` or retry the **identical** body with the same key. Assert one receipt and one mark. A changed body with the same key returns `409`. Stale revision means refresh and ask for reselection; never silently resend the request (`docs/architecture/v3/RELATIONSHIP-OS.md:103–122,169–180,184`).
4. Render confirmed revision-scoped slices while preserving selection, link/tab order and accessible overlap state. Hydrate ordered changes from `GET /v3/threads/:id/annotations`; after losing a cursor, replace local data from a newly authorized snapshot. Remove old marks and quotes on retraction or access loss, including after reconnect. Discard delayed responses for an old revision or old profile after a switch; ignore events outside the current authorized projection. Do not move a mark unless context makes the new anchor unique; otherwise keep the previous-revision link when access permits. An unfinished or cross-message selection does not submit.

## Korean typography

Swift uses native text layout, not a CSS word-break rule. Neither the parser tests nor the Swift table wrapping code prove CSS equivalence (`ArcaMarkdown.swift:73–100,224–265`; `MarkdownParsingTests.swift:449–473`). Start with language-aware `lang="ko"` where the content language is known. Compare `word-break: keep-all` (avoid breaking inside Korean words) against `word-break: normal` (allow language-specific breaks within Korean runs); pair the former with `overflow-wrap: anywhere` so overlong unbroken content can still fit. Use `white-space: pre-wrap` for rendered authored prose runs, not for table/card layout; use `white-space: pre` for horizontal code scroll. In flex/grid ancestors use `min-inline-size: 0` so an unbroken run does not widen the message. See [CSS Text: word-break](https://www.w3.org/TR/css-text-3/#word-break-property), [overflow-wrap](https://www.w3.org/TR/css-text-3/#overflow-wrap-property) and [white-space](https://www.w3.org/TR/css-text-3/#white-space-property).

Use the actual packaged app's WKWebView and the current SwiftUI app at matching viewport/font scales. Check mixed Hangul/Latin, punctuation before particles, Korean headings, long URLs, emoji, long table cells, narrow bubbles, dynamic text size, selection and copy. Record line breaks for both CSS choices; use whichever best matches Swift and preserves readable text. This is a new CSS policy, not a port of a Swift rule. Do not tie Korean typography to the bold normalization heuristic. Exact Swift vs WebKit wrap and VoiceOver behavior are **Unverified**.

## Test gates by phase

| Phase | Required evidence |
| --- | --- |
| P1 — read-only | Unmodified macOS `MarkdownTests` plus regenerated golden baseline. Desktop matches the contract on normalized block structure, relevant inline runs, labels, table text, copied code, compact/search text, and source spans. Add a pinned [CommonMark spec corpus](https://github.com/commonmark/commonmark-spec) and [GFM spec subset](https://github.github.com/gfm/) for the base grammar (tables, autolinks, strike, tasks and references). Catalogue justified compatibility differences; a raw match on block shape is not a P1 pass. |
| P1 — safety and UI | Pass the fail-closed packaged CSP, effective per-window capability, real validator/observer, network and clipboard gates, including deliberate control failures. Verify semantic tables, exact code Copy, Korean wrapping, keyboard and VoiceOver. Record the packaged baseline for the populated-thread workload and approve D9 metrics/thresholds before P2 sign-off. |
| P2 — streaming | Snapshot incomplete tables, Setext, fences, nested lists, references and Korean delimiter cases. Test both chunk patterns and assert D9 input-to-paint and scroll-anchor limits, bounded jobs, stable sealed DOM and exact final flush. Generated tokens never leak. |
| P2 — annotations (synthetic) | Assert the known second-occurrence range and round-trip mappings. Cover escapes, entities, CRLF, mixed runs and selection spanning cells. Inject a lost reply and check one confirmed mark on identical retry; test changed-body 409, stale revision and reselection, permission loss/retraction on reconnect and a delayed old-revision or old-account response after a switch. Do not submit from an unfinished draft, unknown projection, decoration or cross-message selection. |
| P4 — live integration | Replay a representative lost-reply/identical-retry case against Harness v3 with synthetic content in the live integration environment. Confirm one durable mark on reopen and cleared state when access is removed. Verify revision/quote validation, ordered updates and permissions, without reusing production content. |

## Open questions

- Do we keep Swift's exact legacy standalone bold heading rule in all Arca Markdown, or only in generated prose and existing content? Keep math literal in P1; decide whether new documents get a separate authoring profile later.
- What is the typed wiki link syntax and stable document identifier? Do not infer a route from a relative external URL until this is defined.
- Which stored canonical text projection does Harness v3 use for links, raw HTML, tables, code, hidden markup and CRLF? Obtain a backend fixture before P2. Highlight persistence fails closed until desktop and Harness v3 reproduce it.
- Does the owner want highlighting after P1? If so, benchmark lazy, per-language tokenization in WKWebView; do not accept the bundle cost or parsing time solely from the Node spike.
- Is a common Rust implementation practical after P2 without maintaining patch sets in two parsers? Reevaluate with the P1/P2 fixture set, source sequences and real desktop bridge measurements.

## Replication Appendix

A reader with access to this checkout can rerun the spike from the [checked-in measurement sources](./evidence/markdown/README.md).

**Access required:** this repo with the `553394c8` Git object, macOS with Xcode and SwiftPM, Python 3, Node/npm, Cargo with the `wasm32-unknown-unknown` target, and `wasm-bindgen`. The recorded run used Swift 6.3.2, Node 26.5.0, npm 11.17.0, Rust 1.98.0 and `wasm-bindgen` 0.2.129. Registry access is needed for dependencies; no Arca app, credentials or live service are needed. The [native Swift probe](./evidence/markdown/swift-probe/) is reproducible from the repo and separate from these counts.

**Snapshot date:** 2026-11-27 KST.

### Signal definitions

| Signal | Included | Excluded or alternative |
| --- | --- | --- |
| Unmodified Swift test result | XCTest method status in a scratch release test target, with source bytes checked against `553394c8` | App-linked Xcode scheme or visual pass; neither was run here |
| Structural parity | Exact equality of normalized shape per (test, source) pair and separate adversarial case | Inline runs, link policy, cell contents, quote internals, clipboard and WebView behavior; measuring these can move the scores |
| Minified/gzip bytes | One browser ESM entry per configuration, React external, gzip level 9 | Host app, lockfile, lazy loading/network compression overhead, total app bundle |
| WASM bytes | Individual post-bindgen release `.wasm`, no default CLI/HTML features for Comrak/pulldown-cmark | Node loader, browser loader, full AST bridge, gzip or code-signed bundle |
| Timing | Warm Node parse or JS→WASM→block JSON call; one synthetic large message | WKWebView, first parse, full WASM AST/spans, rendering, IPC and thread performance |

**Outcome sensitivity:** markdown-it is the fastest measured JS parser but has weaker leaf positioning and needs a task plugin. Switching from positions and footprint to parse time alone would favor that candidate. Structural-only counts would miss Markdown URL policy failures and interior code/table differences. An application-ready AST bridge may also change the WASM order.

### Verbatim queries

Run from the repo root. Copy the measurement sources into a fresh temporary directory. Use the exact npm direct pins and the verified lock regeneration in this block; the Rust lockfile is checked in. See the [evidence index](./evidence/markdown/README.md) for inputs and outputs.

```bash
set -e
REPO=$(git rev-parse --show-toplevel)
SCRATCH=$(mktemp -d)
cp -R "$REPO/docs/rust-rewrite/evidence/markdown/." "$SCRATCH/"
cd "$SCRATCH"

P=apps/arca/ArcaVoice/Features/Shared/MarkdownParsing.swift
T=apps/arca/MarkdownTests/MarkdownParsingTests.swift
mkdir -p Original/Tests Instrumented/Tests
cp Package.swift Original/Package.swift
cp Package.swift Instrumented/Package.swift
git -C "$REPO" show "553394c8:$P" > Original/Tests/MarkdownParsing.swift
git -C "$REPO" show "553394c8:$T" > Original/Tests/MarkdownParsingTests.swift
cp Original/Tests/MarkdownParsing.swift Instrumented/Tests/MarkdownParsing.swift
cmp Original/Tests/MarkdownParsing.swift Instrumented/Tests/MarkdownParsing.swift
cp adversarial.json Instrumented/adversarial.json
python3 generate-swift.py
swift test --package-path Original -c release > swift-original.log 2>&1
swift test --package-path Instrumented -c release > swift-instrumented.log 2>&1
cp Instrumented/swift-fixtures.json swift-fixtures.json

npm install --package-lock-only --before=2026-11-26T16:45:00Z --no-audit --no-fund
shasum -a 256 -c package-lock.sha256
npm ci --no-audit --no-fund
node size.mjs > js-size.log 2>&1

wasm-bindgen --version
rustup target list --installed
for candidate in markdown-rs comrak pulldown-cmark; do
  cargo build --locked --manifest-path wasm/Cargo.toml --release \
    --target wasm32-unknown-unknown --features "$candidate"
  wasm-bindgen --target nodejs --out-dir "wasm-out/$candidate" \
    wasm/target/wasm32-unknown-unknown/release/spike.wasm
done
printf '{"type":"commonjs"}\n' > wasm-out/package.json
wc -c wasm-out/*/spike_bg.wasm > wasm-size.log
node compare.mjs > compare.log 2>&1
node inline-probe.mjs > inline-probe.log 2>&1
```

Both SwiftPM copies use one XCTest target and a byte-identical parser from the pinned source. The instrumented test file forwards calls to that parser and leaves expectations unchanged. Search inputs are captured at row construction/search. The only added test flushes captured fixtures to JSON. The unmodified-parser precedent is [`markdown-verifier-spike.swift`](./evidence/plan/markdown-verifier-spike.swift).

Version and release metadata, with the current directory still set to the temporary directory:

```bash
node --version; npm --version; rustc --version; swiftc --version; sw_vers
for package in $(node -p 'Object.keys(require("./package.json").dependencies).join(" ")'); do
  version=$(node -p 'require("./package.json").dependencies[process.argv[1]]' "$package")
  npm view "$package@$version" version license repository.url gitHead --json
  npm view "$package" time --json
done
cargo info markdown@1.0.0
cargo info comrak@1.2.0
cargo info pulldown-cmark@0.13.6
python3 crate-publication.py
```

For Rust release dates the script reads `pubtime` from the published crates.io index. Package source pins come from npm `gitHead` or the published crate's `.cargo_vcs_info.json` metadata.

### Derivation pseudocode

```text
WARMUP = 15; SAMPLES = 50; P95 = 0.95; GZIP_LEVEL = 9
BEAT_REPEATS = 100; LINES_PER_BEAT = 20
payload = repeat(synthetic_beat, BEAT_REPEATS)
inputs = deduplicate_by_test_and_source(recorded_parser_calls_and_search_inputs)
all_cases = inputs + adversarial_cases
shape = [block_kind, heading_level?, list_start_and_nested_task_state?,
         table_column_count_alignments_and_row_count?]
agreements[candidate, group] = sum(normalize(swift) == normalize(candidate) for group)
differing = cases where any candidate shape differs from Swift
unique_differing_source_count = count_distinct(differing.exact_source)
minified = byte_count(esbuild(entry, minify=true, target=safari17, external=React))
gzip = byte_count(gzipSync(minified_bytes, level=GZIP_LEVEL))
wasm = byte_count(post_bindgen_individual_module)
median = (sorted_samples[24] + sorted_samples[25]) / 2  # zero-based
p95 = sorted_samples[ceil(SAMPLES * P95) - 1]
for candidate: format median and p95 to two decimal places
```

The Rust release profile uses `opt-level="z"`, `lto=true`, one codegen unit, stripping and panic abort with `wasm-bindgen 0.2.129`. Use one Cargo feature and one post-bindgen output directory per candidate. The JS runner reuses parser options/wrappers, rotates the order each iteration, and stores every timing sample. Browser bundling targets Safari 17 to fix the transform baseline, not to claim Safari or WKWebView verification.

### Rebuild command

Run the first command block above from the repo root. No document rendering build applies. Run the [native Swift probe command](./evidence/markdown/swift-probe/markdown-probe-command.txt) separately from the repo root; it must match the recorded output. Confirm the npm checksum before `npm ci`; the metadata query is optional. Check `js-size.log` and `wasm-size.log` against the byte tables, and `compare.log` against the suite counts, shape totals and duplicate-source case IDs. A missing candidate fails the comparison. Join unequal shapes in `comparison.json` to the [sanitized index](./evidence/markdown/spike-summary.md) using their one-based JSON positions. Check the two Swift XCTest logs and `inline-probe.log` separately. Timing can drift; retain fresh samples rather than expecting identical percentiles. Review the rendered GitHub tables, code fences and links before publishing.

### Drift, limits and known gaps

- Versions, registry data, transitive dependencies, host load and compiler settings affect outputs. Use the verified npm lock regeneration and the checked-in Rust lockfile, not the newest package by name.
- Test-derived case counts are not independent examples of real Arca usage; long stress inputs and streaming prefixes dominate portions of the corpus. Raw shape excludes content, and the Rust adapter projects less than a full source-mapped AST. The subset is not a full CommonMark/GFM conformance test.
- **Unverified:** a shipped Tauri rendering/CSP/opener path; actual copy and accessibility behavior in both native Swift and WKWebView; Korean line-break parity; real-thread performance and WebView timing; complete inline/test parity; native UniFFI and Rust deployment costs; confirmed Harness v3 canonical projection and service integration. No account, app, real chat or sensitive fixture was used.
- The Swift fixture harness verified parser-only behavior in original inputs. The separate [native CRLF/autolink probe](./evidence/markdown/swift-probe/markdown-probe-command.txt) compiles the same pinned parser; its [output](./evidence/markdown/swift-probe/markdown-probe.log) is not counted in the six-way comparison. No claim is made that the original Swift view or Xcode build passed in this spike.
