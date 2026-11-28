# Markdown spike evidence

Run the [replication commands](../../markdown.md#replication-appendix) from the repo root. Only source fixtures, measurement inputs and the sanitized disagreement index are checked in. The [evidence policy](../README.md) describes raw logs and local outputs.

| Input | Used for |
| --- | --- |
| [`Package.swift`](Package.swift), [`generate-swift.py`](generate-swift.py), [`Capture.swift`](Instrumented/Tests/Capture.swift) | Run the original Swift XCTest methods and generate the instrumented test copy. Both runs use the unmodified parser from `553394c8`. The generator also creates the synthetic benchmark payload. |
| [`adversarial.json`](adversarial.json) | Synthetic HTML, URL, table, list and CRLF cases; never load their URLs or interpret their HTML. |
| [`package.json`](package.json), [`package-lock.sha256`](package-lock.sha256), [`size.mjs`](size.mjs) | Exact JS package versions, npm lock verification and minified/gzip browser entry measurements. |
| [`wasm/Cargo.toml`](wasm/Cargo.toml), [`wasm/Cargo.lock`](wasm/Cargo.lock), [`wasm/src/lib.rs`](wasm/src/lib.rs) | Locked Rust dependencies and one WASM block-shape adapter per parser. |
| [`compare.mjs`](compare.mjs), [`inline-probe.mjs`](inline-probe.mjs) | Normalize block shapes, compare them, emit timing samples and inspect selected inline constructs. |
| [`swift-probe/`](swift-probe/) | Run the [native probe](swift-probe/markdown-probe-command.txt) against the pinned Swift parser and compare the [observed output](swift-probe/markdown-probe.log): bare and angle-bracket HTTPS/email autolink, bare `www` becomes HTTP, CR leaks into heading/list text, CRLF Setext remains prose, and the CRLF closing fence appears in the code payload. |
| [`crate-publication.py`](crate-publication.py) | Read release dates from the published crates.io index. |
| [`spike-summary.md`](spike-summary.md) | Categorize every differing block-shape input without including fixture bodies. |

Regenerate the npm lock with npm 11.17.0 and `--before=2026-11-26T16:45:00Z`. The lock exceeds this directory's per-file limit. The checksum verifies the regenerated lock with the published exact-version manifest. The original measurement lock used dependency ranges in its root manifest and had SHA-256 `1294b0c7cffb5d22662e6f3315cf4f250f118ff310bbec14c4beaec53fcd1bb4`. The regenerated lock has identical non-root package records, including resolved versions and integrity values.
