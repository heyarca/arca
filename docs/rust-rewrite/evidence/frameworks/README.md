# Desktop framework measurement evidence

These small text files support [the framework research](../../research.md). Bulky original logs stayed local. The checked-in tables omit PIDs, home paths and process dumps. Run the scripts on your test Mac and keep any new raw logs private.

| File | What it records |
| --- | --- |
| [Bundle sizes](bundle-sizes.tsv), [process footprint](process-footprint.tsv), [sample attribution](sample-attribution.txt) | Sanitized observations: allocation and archive sizes, process counts and bytes by role, and the successful Tauri attribution check. `TOTAL` sums role rows; Claude's native host is not a GUI session. |
| [Toolchain](validation.log), [OpenPickle archive size](openpickle-zip.log) | Exact toolchain versions, the openpickle source commit, and the raw ZIP size in bytes. |
| [Installed-app sampler](installed-apps.py), [Tauri sampler](tauri-sample-v2.py), [GPUI sampler](gpui-sample.py), [GPUI wrapper](gpui-wrap.py) | Scripts as run. The installed-app script only reads bundles and samples running processes. The other samplers launch only these locally built fixtures. |
| [Tauri HTML](tauri-min/dist/index.html), [Tauri manifest](tauri-min/src-tauri/Cargo.toml), [Tauri config](tauri-min/src-tauri/tauri.conf.json) | Input files used with the `cargo tauri init` 2.11.4 template. Use the generated icons and bootstrap files. |
| [GPUI manifest](gpui-min/Cargo.toml), [GPUI source](gpui-min/src/main.rs) | Inputs for the GPUI 0.2.2 release fixture. |
| [Tauri packages](tauri-resolved-packages.tsv), [GPUI packages](gpui-resolved-packages.tsv), [lockfile fingerprints](lockfile-sha256.tsv) | Snapshots of the version lists and SHA-256 fingerprints of the original `Cargo.lock` files. The complete lockfiles are not published. Rebuilding the fixtures from these files is approximate, not byte-for-byte. |
| [Linear ZIP directory check](linear-zip-directory.tsv), [verification script](verify-linear.py) | The publisher's macOS artifact contains Electron Framework and `app.asar`. Only ZIP directory metadata was fetched; no payload was installed or run. |

The Tauri sampler as run has a fallback to new WebKit PIDs if resource-coalition attribution does not produce helpers. That fallback is not sufficient evidence on a shared desktop. In this snapshot the selector used the matching resource-coalition set, and every selected process exited with the fixture. For any new sample, discard memory figures if the coalition does not match the lifecycle set or the selected helpers outlive the fixture.
