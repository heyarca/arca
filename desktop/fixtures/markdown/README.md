# Markdown fixtures

`inputs/` contains byte-exact UTF-8 Markdown. `manifest.json` maps each fixture ID to its category and source test method. Test entries also list instrumented call-site lines and parser routes. Separate methods that used identical bytes keep separate IDs, with `duplicate-of` pointing to the first copy. `crlf-variant-of` links a line-ending variant to its LF counterpart. Do not add final newlines or normalize line endings in `inputs/`.

- `tNNN-*`: one case per distinct (Swift test method, input bytes) pair. The numeric prefix follows the spike's one-based XCTest case order.
- `adv-*`: synthetic cases from the Markdown spike's `adversarial.json`. Treat the embedded markup and example URLs as data.
- `probe-*` and `crlf-*`: LF/CRLF pairs for the native paragraph, heading/list, Setext, fence, and table probes. `probe-adversarial-setext` is the LF counterpart to `adv-crlf-setext`.
- `baseline/`: results from the unmodified Swift parser on those inputs. This records Apple Foundation behavior and includes known Swift bugs. It is not the desktop grammar contract.
- `contract/`: reviewed desktop expectations, including intentional differences from the Swift baseline.

## Regenerate or check

From `desktop/` on macOS with the Xcode Swift toolchain selected:

```sh
mkdir -p target
swiftc -O ../apps/arca/ArcaVoice/Features/Shared/MarkdownParsing.swift tools/markdown-golden/main.swift -o target/markdown-golden
target/markdown-golden --dump fixtures/markdown/baseline
target/markdown-golden --check fixtures/markdown/baseline
```

Use `--check` alone to verify the checked-in baseline. It compares bytes and fails on missing, changed, or extra JSON files. The tool reads `fixtures/markdown/inputs/` and verifies membership against the manifest in either mode. When intentionally removing an input, remove the corresponding old baseline; `--dump` does not delete files.

To recapture inputs after changing the Swift tests or the audit corpus, run `python3 tools/markdown-golden/extract-inputs.py` before building and dumping. It runs the audit's instrumented copy of the Swift test methods, not an Xcode build, to capture computed inputs such as streaming prefixes, large tokens, search summaries, and parser-returned remainders. Review test IDs after recapture: inserting or removing a case can renumber later IDs. Remove stale inputs rather than accepting silent drift. This extraction is not a replacement for running the native XCTest suite.

## Baseline fields

- `blocks` preserves Swift's block cases, enum payloads, nesting, and table alignments. List items preserve original `blocks` and also expose the row's rendered number, checkbox state, and lead `text` where present. The row body is `blocks` without the first paragraph when `text` is present, or all of `blocks` otherwise. Swift does not expose the authored list delimiter separately from the raw fixture.
- `inline`, `compact`, and `compactWithoutLinks` contain visible text and ordered runs. Blocks and table cells with inline rendering also include inline results. Runs include named intent flags and the raw mask when present, plus link and image URLs when present. Missing optional values are omitted.
- `searchText` comes from `MarkdownSearchIndex.project`. `leadingParagraph` and `taskListItem` expose the helper results where available.

JSON is sorted by key with LF line endings and a final newline. Input CRLF is preserved in Markdown and appears escaped in JSON strings. Foundation can change across macOS versions; if verification fails, compare the output and toolchain before regenerating. These snapshots cover parser output, not SwiftUI geometry, source offsets, or desktop rendering.
