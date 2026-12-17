# Desktop framework research

## Summary verdict

Use Tauri v2 for the Arca desktop UI and keep the engine in the Rust core. Keep iOS and Apple Watch in SwiftUI. Tauri can host the React UI without shipping Chromium, but a production footprint, Korean input correctness, and Windows parity are release gates—not properties of the framework.

The reason to choose Tauri over Electron is the combination of a system WebView, an in-process Rust host, and reuse of portable T3 Code UI. The reason to choose it over GPUI is that Arca can use real DOM text controls, Markdown selection and browser accessibility semantics rather than implementing those behaviors itself. SwiftUI is the behavior baseline and remains the right place for the Apple mobile experience. None of these comparisons imply a fixed app size, memory use, refresh rate or developer speedup.

Evidence cutoff: 2026-11-27 KST. Repository baseline: `553394c8`. Harness v3 already puts T3 Orchestrator V2 behind an internal adapter and a process boundary (`docs/architecture/v3/ARCHITECTURE.md:7–21`). A desktop shell choice does not move that boundary or make the T3 Code desktop shell portable as-is.

Use the `desktop/` prototype to validate three behaviors before setting product budgets:

1. One real transcript, including Markdown selection and streaming without scroll jumps.
2. One Korean composer, tested in both packaged desktop WebViews.
3. One native operation through the Rust host, with no unsigned or unauthenticated fallback.

## Facts

### Tauri v2

| Topic | Verified fact and implication for Arca |
| --- | --- |
| Stable releases | The latest stable published Rust crate was [Tauri 2.12.7](https://github.com/tauri-apps/tauri/releases/tag/tauri-v2.12.7); the latest stable [Rust CLI was 2.12.6](https://github.com/tauri-apps/tauri/releases/tag/tauri-cli-v2.12.6). These version separately. The local build uses the installed CLI 2.11.4 and resolves the crate to 2.12.7. |
| Process model | The [Rust host owns native windows, integration and IPC](https://v2.tauri.app/concept/process-model/). Tauri uses [WRY](https://github.com/tauri-apps/wry) over WKWebView on macOS/iOS, WebView2 on Windows, WebKitGTK on Linux, and Android System WebView on Android. WebViews use separate processes; macOS [WebKit](https://docs.webkit.org/Deep%20Dive/Architecture/WebKit2.html) and [WebView2](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-model) are not single processes. Do not budget from the Rust host alone. |
| IPC | Use [commands](https://v2.tauri.app/develop/calling-rust/) for typed request/response, [events](https://v2.tauri.app/develop/calling-frontend/#event-system) for occasional notifications, and [channels](https://v2.tauri.app/develop/calling-frontend/#channels) for ordered streams. Keep audio frames, model credentials, database handles and child processes out of the frontend. Stream only the data needed to render; verify high-rate UI updates with a real workload. |
| Access | [Capabilities](https://v2.tauri.app/security/capabilities/) scope permissions by window/webview, platform and applicable resources. Permissions merge across a window's capabilities. Use an explicit allowlist for Arca commands ([registered app commands are otherwise allowed by default](https://v2.tauri.app/security/capabilities/#configuration-files)); do not give remote pages core permissions. Capability checks complement, not replace, Rust validation and Harness v3 authorization. |
| Apple OS support | Bundle [configuration](https://v2.tauri.app/reference/config/) defaults to macOS 10.13, iOS 15.0 and Android API 24; these are configuration defaults, not verified floors for Arca. Existing Arca targets macOS 15.0, iOS 26.0 and watchOS 26.0 (`apps/arca/project.yml:2–7`). Keep the current macOS floor for the first port and test the actual native API availability there. Windows product floor is a separate decision. |
| Native integration | Tauri supports [iOS and Android targets](https://v2.tauri.app/start/prerequisites/#configure-for-mobile-targets) and [native Swift and Kotlin/Java plugin code](https://v2.tauri.app/develop/plugins/#mobile-plugin-development). On macOS, use [objc2 generated framework bindings](https://github.com/madsmtm/objc2) for supported AppKit/AVFoundation APIs, or a small [Swift bridge via swift-rs](https://github.com/Brendonovich/swift-rs) when simpler. Confirm API availability, main-thread calls, entitlement/permission prompts and device changes on the minimum OS. On iOS the existing SwiftUI app owns the recording session and [ActivityKit](https://developer.apple.com/documentation/activitykit/displaying-live-data-with-live-activities) UI. No Tauri watchOS target is documented. |
| Distribution | Tauri documents [macOS signing/notarization](https://v2.tauri.app/distribute/sign/macos/) and [Mac App Store distribution](https://v2.tauri.app/distribute/app-store/). Developer ID + hardened runtime + notarization is the direct distribution path. The Mac App Store has a separate [App Sandbox](https://developer.apple.com/documentation/security/app-sandbox) review surface; signing support does not establish that local execution, sidecar, worktree access and audio entitlements pass review. Prototype the signed/notarized path before promising Store parity. |

### Desktop integrations

Official Tauri facilities to evaluate. Installing a plugin is not the same as exposing it to the webview.

| Need | Facility and proposed use |
| --- | --- |
| Direct app updates | [Updater](https://v2.tauri.app/plugin/updater/). Use signed update artifacts for direct distribution; test upgrade and rollback. The app signing identity and the updater artifact signature solve different problems. |
| Handoff and one main instance | [Deep Linking](https://v2.tauri.app/plugin/deep-linking/) plus [Single Instance](https://v2.tauri.app/plugin/single-instance/). Route an incoming link to the live app; validate both the URL and the authenticated action. |
| Capture shortcut and notifications | [Global Shortcut](https://v2.tauri.app/plugin/global-shortcut/) and [Notification](https://v2.tauri.app/plugin/notification/). Gate shortcut registration and notification authorization separately. Windows notification support differs for installed apps. |
| Tray, menus and visual effects | Native [Tray](https://v2.tauri.app/learn/system-tray/) and [window menus](https://v2.tauri.app/learn/window-menu/) are core APIs. [Window effects](https://docs.rs/tauri/2.12.7/tauri/window/enum.Effect.html) are OS-specific, not a substitute for CSS. Use opaque fallbacks. The [`macOSPrivateApi` switch](https://v2.tauri.app/reference/config/#macosprivateapi) is a no-op in Tauri 2.12.1+. Do not use the switch as proof of Store compliance; review the actual effects and APIs used. |
| Window restore and launch at login | [Window State](https://v2.tauri.app/plugin/window-state/) and [Autostart](https://v2.tauri.app/plugin/autostart/). Test restored bounds after display changes; make launch at login a user preference. |
| Data | [Store](https://v2.tauri.app/plugin/store/) for UI preferences if needed. [SQL](https://v2.tauri.app/plugin/sql/) supports SQLite, but do not give frontend SQL access to the brain. The Rust core owns WAL, FTS5 and vector indexing (`docs/architecture/v3/MEMORY-ENGINE.md:3–20,232`). |
| Child process | [Shell plugin](https://v2.tauri.app/plugin/shell/) and [external binaries](https://v2.tauri.app/develop/sidecar/) can ship sidecars. Use a narrow Rust-owned lifecycle for T3 Orchestrator V2; don't grant frontend shell execution. |

### Electron, GPUI and SwiftUI

| Option | Verified facts and implication |
| --- | --- |
| Electron | Bundles Chromium and Node.js and uses [main, renderer and utility processes](https://www.electronjs.org/docs/latest/tutorial/process-model); the [supported platforms](https://github.com/electron/electron#platform-support) are macOS, Windows and Linux. T3 Code's [pinned desktop manifest](https://github.com/pingdotgg/t3code/blob/8bbdd3366783449884645243a5b77666cb00844b/apps/desktop/package.json) depends on Electron. Chromium reduces browser-engine divergence but does not normalize OS text rasterization, native controls, shortcuts or IMEs. Electron offers more shell-level alignment with T3 Code, not feature parity without integrating the backend and permissions. |
| GPUI | Zed's [GPU-rendered Rust framework](https://gpui.rs/) is an active, [pre-1.0 project](https://github.com/zed-industries/zed/blob/main/crates/gpui/README.md). The [published `gpui` 0.2.2 README](https://docs.rs/crate/gpui/0.2.2/source/README.md) names macOS and Linux. Zed's current source has [Metal on macOS and Win32/DirectWrite on Windows](https://github.com/zed-industries/zed/blob/main/crates/gpui/README.md), including a [DirectX renderer](https://github.com/zed-industries/zed/blob/main/crates/gpui_windows/src/directx_renderer.rs). Do not infer a turnkey Windows dependency from Zed shipping a Windows build. No mobile/watch target is documented. |
| GPUI input and accessibility | App widgets implement the [input-handler contract](https://docs.rs/gpui/0.2.2/gpui/trait.EntityInputHandler.html). Current GPUI main documents [AccessKit, stable IDs, roles and actions](https://github.com/zed-industries/zed/blob/main/crates/gpui/src/_accessibility.rs); this is not proof of parity on the published crate or Windows ([Zed #41138](https://github.com/zed-industries/zed/issues/41138)). Plan explicit text input/selection/accessibility work for custom UI. |
| SwiftUI | [Apple's native UI framework](https://developer.apple.com/xcode/swiftui/) is already the baseline. Arca's current build has a joint Apple desktop/mobile target and separate watch target (`apps/arca/project.yml:130–140`, `405–417`). Use it to compare audio permission flows, app/window behavior and native input. It is not a Windows UI path. |

Under the new `desktop/` workspace, the portable T3 Code surface is the [web app and its React/Tailwind dependencies](https://github.com/pingdotgg/t3code/blob/8bbdd3366783449884645243a5b77666cb00844b/apps/web/package.json), not the Electron boot/preload API, auth flow, installer, tray or native bridges. Keep the Rust boundary small and replace shell calls. Preserve notices and review dependencies for any imported code (`docs/architecture/v3/ARCHITECTURE.md:112`).

## Measurements

### Installed applications: one quiet-session snapshot

Apple M1 Max, 64 GB, macOS 26.2 (25C56), arm64. Sampled at 00:41 KST on 2026-11-27. Installed apps were not launched, restarted or interacted with. Slack and Notion were already running, with uncontrolled windows, account state and time since launch. “Quiet-session” means no scripted test load was added; their internal background activity was not measured.

Bundle size is allocated disk KiB (`du -sk`), not download size. File count includes regular files only. Memory is the sum of `/usr/bin/footprint` `phys_footprint` bytes, not RSS. PIDs match bundle executable paths plus descendants (including matching helpers reparented to launchd). For example, this includes Slack's crash reporter and Notion's updater helper. This cannot account for an OS service using memory on the app's behalf outside the attributed process set. A dash is not zero.

| Bundle | Version | Disk KiB (MiB) | Files | App processes measured | Physical MiB | RSS MiB (diagnostic only) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Slack | 4.53.292 | 279,664 (273.11) | 322 | 7 | 538.23 | 798.73 |
| Notion | 7.44.0 | 269,456 (263.14) | 156 | 8 | 911.33 | 1,194.28 |
| Cursor | 3.27.22 | 1,529,552 (1,493.70) | 21,257 | — | — | — |
| Claude | 1.40609.1 | 842,920 (823.16) | 3,276 | — | — | — |
| ChatGPT | 26.1027.61615 | 1,816,380 (1,773.81) | 4,003 | — | — | — |
| ARCA | 1.0 (33) | 42,924 (41.92) | 27 | — | — | — |
| OpenPickle | 1.0.0 | 17,088 (16.69) | 4 | — | — | — |

Claude's `chrome-native-host` was present. No Claude GUI process was present, so the helper is not a Claude session benchmark. Cursor and Claude include `Electron Framework.framework` in the sampled bundles; Slack and Notion's app-related processes include Electron helpers (see [bundle sizes](evidence/frameworks/bundle-sizes.tsv) and [process roles](evidence/frameworks/process-footprint.tsv)). OpenPickle also compressed to **6.79 MiB ZIP** (7,117,105 bytes) without running it. Its source uses GPUI 0.2.2 ([`crates/openpickle-desktop/Cargo.toml:17`](https://github.com/junhoyeo/openpickle/blob/1cec4c3/crates/openpickle-desktop/Cargo.toml#L17)). These are examples of installed products, not a framework-only comparison.

### Minimal release builds: test apps only

| arm64 sample | Allocated disk KiB (MiB) | ZIP bytes (MiB) | Files | Processes | Physical MiB | RSS MiB (diagnostic only) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Tauri crate 2.12.7, CLI 2.11.4, static HTML | 9,996 (9.76) | 2,986,044 (2.85) | 3 | 4 | **64.05** | 174.22 |
| GPUI crate 0.2.2, one `div` | 5,416 (5.29) | 2,112,271 (2.01) | 2 | 1 | **40.83** | 85.81 |

- Both are release builds. Tauri displays a static page from bundled assets. GPUI displays one label and has a hand-wrapped `.app`. No React, production signing/notarization, connectors, native integrations, transcript, SQLite workload, audio or T3 Orchestrator V2. Cold start to visible/interactive UI is **Unverified**; `/usr/bin/open` completion is not UI readiness.
- Tauri: sampled after 60.12 s. The host was 30.83 MiB; the GPU, Networking and WebContent helpers together were 33.22 MiB. All had PPID 1, so a process-tree-only count would miss the three helpers. They matched the host's resource coalition (`proc_pidinfo`, [XNU flavor definition](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/proc_info_private.h), resource slot 0 per [XNU coalition header](https://github.com/apple-oss-distributions/xnu/blob/main/osfmk/mach/coalition.h)), appeared after launch, and all exited with the host. Pre-existing WebKit helpers were excluded. The first attempt's short buffer failed. The [sanitized excerpt of the successful log at line 34](evidence/frameworks/sample-attribution.txt) shows that all four processes matched by resource coalition, so the sampler did not use its weaker fallback to newly seen WebKit PIDs. Discard a future sample that uses the fallback.
- GPUI: sampled after 60.14 s. The sampler counted only the fixture executable, not unattributed GPU or system-service cost. This substitutes for a minimal GPUI measurement because the existing OpenPickle GUI was not running and was not started. No frame-rate benchmark was run.
- Footprint is more useful for this sizing question than raw RSS, which includes resident shared pages that can be counted for multiple processes ([Apple memory deep dive](https://developer.apple.com/videos/play/wwdc2018/416/)). A sum of per-process accounting is still not a system-wide incremental RAM measurement; shared allocations, compressed accounting and auxiliary system processes can alter the comparison.

The fixture windows [overlapped](evidence/frameworks/sample-attribution.txt): GPUI had opened by the time Tauri was sampled, and the two windows did not have controlled focus or visibility. Treat the results as separate observations, not a controlled head-to-head. Repeat with one workload at a time and matching focus and visibility.

The [checked-in evidence index](evidence/frameworks/README.md) links the scripts, fixture inputs, process-role rows and archive sizes. Bulky raw logs stayed local.

## Korean IME

### What the engine gives us, and what it does not

- [UI Events: composition and key events](https://w3c.github.io/uievents/#events-composition-key-events) defines `isComposing` for the composition session. [MDN `keydown`](https://developer.mozilla.org/en-US/docs/Web/API/Element/keydown_event#keydown_events_with_ime) notes that `compositionstart` can follow the first `keydown` and `compositionend` can precede the finishing `keydown`. `isComposing` can be false at those edges; check legacy `keyCode === 229` for IME-processed keys too. `229` is a compatibility signal, not a replacement for composition events.
- WebKit tracked the macOS order issue as [#165004](https://bugs.webkit.org/show_bug.cgi?id=165004). [#311717](https://bugs.webkit.org/show_bug.cgi?id=311717) turned the corrected ordering on, then [#317127](https://bugs.webkit.org/show_bug.cgi?id=317127) disabled it again after regressions. A closed bug is not a guarantee for the WKWebView that ships with a supported macOS version. The exact keyboard event sequence on the test Mac is **Unverified**.
- Tauri [#15924](https://github.com/tauri-apps/tauri/issues/15924) reports dropped keystrokes in a macOS WebView with a third-party IME; it is not specifically a Korean report. Windows reports include first focus of a nonempty field [#15436](https://github.com/tauri-apps/tauri/issues/15436) and misplaced candidate windows across native windows [#16391](https://github.com/tauri-apps/tauri/issues/16391), also tracked in [WRY #1908](https://github.com/tauri-apps/wry/issues/1908). These are risk signals and regression cases, not reproductions on Arca.
- Zed/GPUI has Korean IME reports about [Hanja candidate behavior (#46319)](https://github.com/zed-industries/zed/issues/46319), [Windows language keys (#40335)](https://github.com/zed-industries/zed/issues/40335), and a [Vim chord versus Hangul composition bug (#38616)](https://github.com/zed-industries/zed/issues/38616) with a [GPUI fix (#52192)](https://github.com/zed-industries/zed/pull/52192). DOM text selection is useful, but neither using a DOM nor using native input integration makes a composer automatically correct.

### What openpickle implements

At openpickle `1cec4c3`, the single-line field at [`crates/openpickle-desktop/src/ui/input.rs:1,72–74`](https://github.com/junhoyeo/openpickle/blob/1cec4c3/crates/openpickle-desktop/src/ui/input.rs#L72-L74) holds both selection and marked text. [`:274–317`](https://github.com/junhoyeo/openpickle/blob/1cec4c3/crates/openpickle-desktop/src/ui/input.rs#L274-L317) maps UTF-16 OS offsets to Rust string positions and handles grapheme boundaries. [`:348–453`](https://github.com/junhoyeo/openpickle/blob/1cec4c3/crates/openpickle-desktop/src/ui/input.rs#L348-L453) implements the `EntityInputHandler`, including replacement, marked range, selection, commit and IME bounds. [`:535–570`](https://github.com/junhoyeo/openpickle/blob/1cec4c3/crates/openpickle-desktop/src/ui/input.rs#L535-L570) styles marked text; [`:618–622`](https://github.com/junhoyeo/openpickle/blob/1cec4c3/crates/openpickle-desktop/src/ui/input.rs#L618-L622) registers the field as the native input handler. This is evidence of implementation effort, not a measurement of composition correctness or rich Markdown selection.

### Arca composer contract

Start with a real `textarea` and stable DOM identity. Read committed text from the field after the input event; do not remount it or rewrite marked text while the IME owns it. Track `compositionstart`/`compositionend` per editor. At the end, keep a short guard through the current event turn (e.g. clear on the next animation frame), so finishing `keydown` cannot use the just-finished text as a send shortcut. Validate that fence against genuine rapid second presses; don't add a long arbitrary timeout.

For **Enter and Shift+Enter**, return without sending, inserting your own newline or calling `preventDefault()` when the editor is composing, `event.nativeEvent.isComposing` is true, `event.nativeEvent.keyCode === 229`, or the commit guard is active. Let the IME process the key. Ignore repeat keydowns for the send shortcut. Only a separate, unambiguous non-IME Enter can send; only then suppress the default and dispatch exactly once. Outside composition, Shift+Enter inserts a newline. Do not let implicit form submission or a global shortcut bypass the guard. If a supported runtime still cannot distinguish commit from send, use explicit Send (and test the alternative shortcut) before shipping Enter-to-send there.

### Manual Korean input release checklist

Run this on the minimum and current supported macOS versions in the **packaged WKWebView**, and on the Windows release candidate **in WebView2**, not in a browser preview. Use the system Korean 2-set keyboard and Microsoft Korean IME. Use synthetic text only and log event fields/order, not user text.

- In a fresh field, compose `한글 입력`; verify the first/final syllables, caret and marked-text underline. Repeat in a restored, nonempty draft and at the middle of mixed Hangul, Latin and emoji.
- Commit a syllable/candidate with Enter. No send or extra newline. Press Enter again immediately, and after a pause: exactly one send with the complete draft. Hold Enter through composition and commit: no repeat sends. Repeat with Shift+Enter during and after composition.
- Change language mid-composition; use Space, Backspace and Escape; replace a selection; paste Hangul text. Open and cancel an available Hanja candidate list. Candidate UI stays at the caret and cancellation never sends.
- Switch through main window, preferences and back, and switch away to a different app mid-composition. Verify first focus in a nonempty field, focus restoration and candidate placement on Windows. Check display scaling/secondary monitors.
- In multiline assistant Markdown, drag across mixed Hangul, links and code and copy exactly what's selected. In the composer, check arrow/selection behavior, keyboard-only navigation, VoiceOver and Narrator. Repeat while a response is streaming.
- Log timestamp, event type (`keydown`, `keyup`, `compositionstart/update/end`, `beforeinput`, `input`), key, `isComposing`, legacy code, `inputType`, and send/newline result for failures. Record OS and WebView versions. Passing desktop input is a prerequisite to replacing the SwiftUI baseline.

## Claim check

The numbers in the proposed table are not product budgets. The samples here use MiB (binary), while the proposed sizes say “MB” without defining the unit, workload or packaging method. Correcting the unit does not make the workloads comparable.

| Claim | Verdict | Evidence and correction |
| --- | --- | --- |
| Electron: T3 Code, Cursor, Linear | **Supported** | The [T3 Code desktop manifest](https://github.com/pingdotgg/t3code/blob/8bbdd3366783449884645243a5b77666cb00844b/apps/desktop/package.json) depends on Electron. [Cursor's macOS bundle](evidence/frameworks/bundle-sizes.tsv) contains Electron Framework. Linear's [publisher manifest](https://releases.linear.app/latest-mac.yml) named [the macOS 1.32.8 ZIP](https://releases.linear.app/Linear-1.32.8-universal-mac.zip); [byte-range verification of its ZIP directory](evidence/frameworks/linear-zip-directory.tsv) found Electron Framework and `app.asar`. The [verification script](evidence/frameworks/verify-linear.py) fetched directory metadata only. Linear memory was not measured. |
| Electron: 350–600 MB memory | **Not supported** | In the same quiet-session snapshot, Slack was 538.23 MiB and Notion was 911.33 MiB including helpers. No fixed Electron range; different features and state matter. |
| Electron: ~120 MB install | **Not supported** | Installed bundles in this sample are 263.14 MiB or larger for the verified Electron apps. A compressed installer/download claim is **Unverified** and not what `du` measures. |
| Electron: identical rendering on Mac and Windows because Chromium | **Partly** | [Electron's architecture](https://www.electronjs.org/docs/latest/tutorial/process-model) gives both a Chromium renderer at the pinned version. It does not establish identical glyphs, controls, IME behavior or OS integration. |
| Electron: copy T3 Code features 1:1 | **Not supported** | Can reuse more shell code than Tauri, but the [desktop manifest](https://github.com/pingdotgg/t3code/blob/8bbdd3366783449884645243a5b77666cb00844b/apps/desktop/package.json) includes platform auth, native libraries and build-time tools. Harness v3 keeps its own authorization and adapter (`docs/architecture/v3/ARCHITECTURE.md:7–26`). |
| Electron: perfect Korean IME (DOM) | **Not supported** | The DOM exposes composition; application send logic can still misuse it ([UI Events](https://w3c.github.io/uievents/#events-composition-key-events), [MDN](https://developer.mozilla.org/en-US/docs/Web/API/Element/keydown_event#keydown_events_with_ime)). No Arca Electron composer tested. |
| Electron: AI-agent development is 10× faster | **Unverifiable** | No workload, baseline, or matched implementation and acceptance criteria. |
| Electron: no iOS or Watch target | **Supported** | [Electron platform list](https://github.com/electron/electron#platform-support). |
| Tauri v2: recommended for Arca | **Supported** | System WebView and Rust-owned API allow shared UI code without rebuilding all native components in TypeScript. This is an engineering choice, not proof of superior performance on the full workload. |
| Tauri v2: 80–150 MB memory | **Unverifiable as a production range** | Minimal app was 64.05 MiB physical with its helpers, but 174.22 MiB by RSS. No representative Arca build yet; cannot infer a production range. |
| Tauri v2: ~15 MB install | **Unverifiable** | The minimal `.app` occupied 9.76 MiB and its ZIP was 2.85 MiB. App features, sidecars, architecture and distribution method change both figures. |
| Tauri v2: Mac + Windows; WKWebView and WebView2 differ | **Supported** | [Tauri process model](https://v2.tauri.app/concept/process-model/); the CSS and IME checks below remain necessary. |
| Tauri v2: T3 Code React/Motion/Tailwind features almost directly portable | **Partly** | [Pinned web manifest](https://github.com/pingdotgg/t3code/blob/8bbdd3366783449884645243a5b77666cb00844b/apps/web/package.json) verifies React and Tailwind; Motion was not identified as a direct dependency in that manifest. Components without desktop dependencies can be reused after review; Electron IPC, auth/native integrations, updater and installer are not drop-in. Reuse rate is **Unverified**. |
| Tauri v2: perfect Korean IME (DOM) | **Not supported** | [WebKit ordering revert](https://bugs.webkit.org/show_bug.cgi?id=317127) and [Tauri Windows IME report](https://github.com/tauri-apps/tauri/issues/16391). Test the real packaged composer. |
| Tauri v2: AI-agent development is 9× faster | **Unverifiable** | No matched benchmark or delivery cost measurement. |
| Tauri v2: mobile supported, recording and Live Activity require Swift | **Partly** | iOS and Android supported, with [native plugin hooks](https://v2.tauri.app/develop/plugins/#mobile-plugin-development). Apple recording/Live Activity need native Apple integration, not necessarily that every audio call is implemented in Swift. Arca keeps existing SwiftUI recording UI and [ActivityKit](https://developer.apple.com/documentation/activitykit/displaying-live-data-with-live-activities) rather than porting them. |
| GPUI: 30–60 MB memory | **Unverifiable as a production range** | The minimal window had 40.83 MiB physical, but 85.81 MiB RSS. No OpenPickle or Arca GPUI runtime footprint was measured. |
| GPUI: 120 fps | **Unverifiable** | [GPU-accelerated rendering](https://gpui.rs/) is not a refresh-rate guarantee. No scoped frame timing, display mode or representative workload measured. |
| GPUI: ~15 MB compressed | **Unverifiable** | The minimal bundle was 2.01 MiB ZIP; installed OpenPickle compressed to 6.79 MiB ZIP. Neither establishes a typical package size or Arca size. |
| GPUI: Mac + Windows native, Metal/DirectX | **Partly** | [Current GPUI source](https://github.com/zed-industries/zed/blob/main/crates/gpui/README.md) documents Mac/Windows; Windows has [DirectX renderer code](https://github.com/zed-industries/zed/blob/main/crates/gpui_windows/src/directx_renderer.rs). The released [0.2.2 README](https://docs.rs/crate/gpui/0.2.2/source/README.md) names macOS and Linux, and Arca did not test a supported standalone Windows baseline. |
| GPUI: everything rewritten in Rust | **Partly** | [GPUI](https://gpui.rs/) is not a React/DOM renderer: UI, native input and selection require GPUI code. The Rust core, T3 Orchestrator V2, contracts and existing SwiftUI mobile clients do not inherently need rewriting. |
| GPUI: Korean IME is the biggest risk; Hangul and Markdown drag selection are hard | **Partly** | [Zed Korean IME reports](https://github.com/zed-industries/zed/issues/46319) and openpickle's custom marked-text implementation show meaningful input risk. Drag-selection is a separate UI requirement. “Biggest” and actual behavior on Arca are **Unverified**. |
| GPUI: AI-agent development is 2–3× faster | **Unverifiable** | No matched benchmark or delivery cost measurement. |
| GPUI: no iOS or Watch target | **Supported** | No iOS/watchOS support is described in [GPUI upstream platforms](https://github.com/zed-industries/zed/blob/main/crates/gpui/README.md). |

## Windows

### Runtime, audio and distribution

- **WebView2 Runtime:** Microsoft [includes Evergreen in Windows 11 and says most Windows 10 systems already have it](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution). Still detect it and add the [installer fallback](https://v2.tauri.app/distribute/windows-installer/#webview2-installation-options). Use Evergreen online bootstrapper for normal installs and evaluate the offline installer for managed networks. Fixed Version shifts timely security updates and package size onto Arca; don't prefer it just to freeze CSS. Test a clean system without it and log the installed runtime. Choose a product floor from maintained Windows versions and native API requirements ([Edge OS support](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-supported-operating-systems)); Windows 11 is the initial validation target, not a product support promise.
- **System audio:** [WASAPI loopback](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording) captures audio sent to a render endpoint using shared mode; it is not microphone capture. Keep it in the Rust core. Prototype with the [wasapi crate](https://docs.rs/wasapi/latest/wasapi/) or Microsoft's [windows-rs](https://github.com/microsoft/windows-rs). Per-process capture is a separate [activation API](https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/); verify OS support and semantics before promising it. Test default endpoint changes, silence, sleep/resume, device unplug, mic+loopback clock drift and capture failure without UI freeze. Do not promise recording protected streams.
- **Signing:** Tauri [documents Windows signing](https://v2.tauri.app/distribute/sign/windows/) for its installers. Authenticode-sign the executable, installer and independently shipped executable sidecars; timestamp signatures and verify the signed artifacts on a clean machine. Validate SmartScreen and enterprise policies; signing does not guarantee zero prompts. [MSI/NSIS configuration](https://v2.tauri.app/distribute/windows-installer/) and future Microsoft Store submission are separate release paths.

### Cross-WebView visual checks

| Risk | What to implement and test |
| --- | --- |
| Blur and transparency | [WebKit 18](https://webkit.org/blog/15865/webkit-features-in-safari-18-0/#css) made unprefixed `backdrop-filter` available and changed interoperability. Check blur, gradients, rounded corners, clip/scroll regions and animation in both WKWebView and WebView2; use an opaque or tinted fallback. Native vibrancy/Mica and CSS blur are different paths. |
| Typography | Bundle local WOFF2 for [Pretendard](https://github.com/orioncactus/pretendard), retain its SIL OFL notice and define deliberate Latin, Korean and emoji fallbacks. Use [CSS `@font-face` and `font-synthesis`](https://drafts.csswg.org/css-fonts-4/) rather than relying on platform fonts. Compare baseline, line wrap, weight, Hangul/Latin spacing and selected text at supported display scaling; equal CSS is not a pixel-parity requirement. |
| Scrollbars and scrolling | [CSS Scrollbars](https://drafts.csswg.org/css-scrollbars/) allows platform-appropriate scrollbar presentation. Don't assume a transparent overlay or identical gutter sizes. Check visible/overlay scrollbars, layout shifts, transcript anchors during streaming, keyboard scrolling and high-contrast mode. |
| Release check | Use fixture screenshots on both engines for light/dark/high contrast, CJK text, nested scrollers, dialogs and overflow. Use behavior checks for selection, focus, shortcuts, accessibility and IME. Platform rendering differences need not fail when layout and interaction remain correct. |

## Open questions

1. **Unverified:** full Arca idle/peak footprint, size, cold start and battery use. Run matched scripted scenarios with an empty profile and synthetic representative transcript/project; include T3 Orchestrator V2 when running. Separate dormant desktop, active capture, transcript streaming and shutdown. Publish runtime versions and host/helper/sidecar breakdowns. Compare with SwiftUI under the same fixture; do not compare a static Tauri page against Notion or Slack to claim percentage savings.
2. **Unverified:** Korean IME behavior on the supported macOS floor/current WebKit and on Windows WebView2. Validate the guard and perform the manual matrix above. Capture only synthetic test data.
3. **Unverified:** how much T3 Code UI can be reused. Port one Markdown transcript, one editor/composer and one native IPC call first. Test scrolling, selection, auth boundary and live updates in the packaged UI before estimating the remainder.
4. **Unverified:** audio/native controls at the minimum OS, clean Windows installation and signature verification, Mac App Store eligibility, and assistive-technology parity. Define owners and pass/fail conditions for those checks before setting a release date.
5. **Unverified:** compressed installer sizes of the locally installed Electron apps, Linear runtime memory, Arca GPUI production memory and frame rate, and all developer speed multipliers. None is needed to choose the first desktop port.

## Replication Appendix

**Access required:** An Apple Silicon macOS GUI session, Xcode/SDK, `cargo tauri`, Rust, Python 3, Apple system tools, access to the installed bundles and openpickle checkout, and public source URLs. No account access is needed. See the [checked-in evidence index](evidence/frameworks/README.md) for fixture sources, package version lists and sanitized observations. Snapshot: 2026-11-27 KST (2026-11-26 UTC).

### Signal definitions

| Signal | Definition and reason |
| --- | --- |
| Installed size | `du -sk` KiB, allocated disk blocks; not the byte size of download or logical contents. |
| Regular file count | `find ... -type f`; counts files, not directories or symlinks. |
| ZIP size | `ditto -c -k --keepParent` then `stat -f %z`; compare only ZIP to ZIP. |
| Primary memory | Sum per-PID `phys_footprint` from one `footprint` invocation for the attributed set. Do not parse `Summary Footprint` or `phys_footprint_peak` as if they were the same field. |
| Diagnostic memory | Sum per-PID `ps rss` KiB. RSS includes resident shared pages; it can overcount page sharing across helpers. |

**Outcome sensitivity:** The minimal Tauri sample is 64.05 MiB by physical footprint and 174.22 MiB by summed RSS; reading only the Rust host gives 30.83 MiB by physical footprint. The choice changes which side of the proposed range the result appears on. Neither is a product budget.

### Verbatim queries

The [installed-app sampler](evidence/frameworks/installed-apps.py), [Tauri sampler](evidence/frameworks/tauri-sample-v2.py) and [GPUI sampler](evidence/frameworks/gpui-sample.py) contain the exact commands and selectors. Start in the repo root. Use a fresh working directory and leave installed GUI apps untouched. Run the two fixture sample commands only after the rebuild step below, one at a time.

```sh
EVIDENCE="$PWD/docs/rust-rewrite/evidence/frameworks"
RUN="$(mktemp -d)"
cd "$RUN"
/usr/bin/sw_vers
/usr/bin/uname -m
/usr/sbin/system_profiler SPHardwareDataType | /usr/bin/grep -E '^ +Chip:|^ +Memory:'
/usr/bin/xcodebuild -version
rustc --version
cargo --version
cargo tauri --version
/usr/bin/python3 -u "$EVIDENCE/installed-apps.py" > installed-apps-xcode-python.log 2>&1
/usr/bin/find /Applications/Cursor.app/Contents/Frameworks -maxdepth 1 -name 'Electron Framework.framework' -print
/usr/bin/find /Applications/Claude.app/Contents/Frameworks -maxdepth 1 -name 'Electron Framework.framework' -print
/usr/bin/ditto -c -k --keepParent "$OPENPICKLE_BUNDLE" OpenPickle.zip
/usr/bin/stat -f %z OpenPickle.zip
/usr/bin/python3 -u "$EVIDENCE/verify-linear.py"
# After rebuilding the fixtures:
/usr/bin/python3 -u "$EVIDENCE/tauri-sample-v2.py" > tauri-sample-v2.log 2>&1
/usr/bin/python3 -u "$EVIDENCE/gpui-sample.py" > gpui-sample.log 2>&1
```

Set `OPENPICKLE_BUNDLE` to your existing bundle path before using `ditto`; skip the archive step if it is not available. The installed-app sampler as run uses conventional `/Applications` and paths relative to its user's home directory; point those inputs at your own bundle locations if they differ. Do not launch pre-existing GUI apps to fill missing rows.

For manual verification, `du -sk "$BUNDLE"`, `find "$BUNDLE" -type f -print0`, and `ps -axww -o pid=,ppid=,rss=,comm=` yield the size, file list and PID data. Read bundle version/build from `Contents/Info.plist` (`CFBundleShortVersionString`, `CFBundleVersion`). Resolve PIDs from executable paths and descendants, never from unrelated command-line arguments. Once the PID set is fixed, `/usr/bin/footprint --noCategories --format bytes $PID1 $PID2` returns the records to sum; supply every selected PID, not just the examples. On Tauri, require a matched resource coalition and independently confirm that the same new helpers appear and disappear across the fixture's lifetime. Check `file` on each test binary and count regular files in each test bundle. Compare with the [sanitized measurements](evidence/frameworks/process-footprint.tsv); do not publish raw PIDs or paths.

Stable release signals come from `curl -LsS https://index.crates.io/ta/ur/tauri`, `curl -LsS https://index.crates.io/ta/ur/tauri-cli`, and `curl -LsS https://index.crates.io/gp/ui/gpui` backed by GitHub release records. Filter out yanked and prerelease versions and use the maximum stable version published by the cutoff. For code citations use `git show 553394c8:<path>` in `heyarca/arca-archived` and `git -C "$OPENPICKLE_CHECKOUT" show 1cec4c3:<path>` in your own openpickle checkout. GitHub issue queries corroborate risks; an issue is not a local reproduction.

### Derivation pseudocode

```text
KIB_PER_MIB = 1024
BYTES_PER_MIB = 1048576
SETTLE_SECONDS = 60
COALITION_INFO_FLAVOR = 20
COALITION_BUFFER_BYTES = 256
RESOURCE_COALITION_SLOT = 0
bundle_mib = du_sk_kib / KIB_PER_MIB
zip_mib = archive_bytes / BYTES_PER_MIB
installed_pids = matching_bundle_executable_paths + all_their_descendants
webkit_pids = matching_WebKit_paths_where_resource_coalition_equals_host
assert webkit_pids appeared at launch and vanished after test app exit
physical_mib = sum(phys_footprint_bytes for each attributed PID) / BYTES_PER_MIB
rss_mib = sum(rss_kib for each attributed PID) / KIB_PER_MIB
```

### Rebuild command

No renderer or repository build is needed for the Markdown. These are **approximate fixture rebuilds**: the exact scripts, template CLI version and source inputs are checked in, but the complete original lockfiles are not. Record any difference from the [Tauri](evidence/frameworks/tauri-resolved-packages.tsv) and [GPUI](evidence/frameworks/gpui-resolved-packages.tsv) resolved package snapshots and [original lockfile fingerprints](evidence/frameworks/lockfile-sha256.tsv).

Use the `EVIDENCE` and `RUN` variables above. Check `cargo tauri --version` for 2.11.4 before initializing. The CLI provides the default bootstrap, build script, capability and icons; copy the measured fixture's exact config, manifest and web page over the relevant generated inputs.

```sh
cd "$RUN"
mkdir -p tauri-min/dist
cp "$EVIDENCE/tauri-min/dist/index.html" tauri-min/dist/
cargo tauri init --ci --directory tauri-min --app-name ArcaResearch --window-title ArcaResearch --frontend-dist ../dist
cp "$EVIDENCE/tauri-min/src-tauri/Cargo.toml" "$EVIDENCE/tauri-min/src-tauri/tauri.conf.json" tauri-min/src-tauri/
(cd tauri-min && env CARGO_TARGET_DIR="$PWD/target" cargo tauri build --target aarch64-apple-darwin --bundles app)
cp -R "$EVIDENCE/gpui-min" .
(cd gpui-min && cargo fetch --target aarch64-apple-darwin)
(cd gpui-min && env CARGO_TARGET_DIR="$PWD/target" cargo build --offline --release --target aarch64-apple-darwin)
/usr/bin/python3 "$EVIDENCE/gpui-wrap.py"
```

`cargo fetch` provisions a fresh GPUI cache; the original offline run already had it. Confirm that the rebuilt Tauri resolved crate is 2.12.7 and GPUI is 0.2.2 for a comparable run. Measure only your own no-I/O fixture apps. Verify that the output shows arm64, Tauri helper attribution succeeded without using its fallback, and the selected PIDs exited. Check the displayed MiB against the bytes, then remove the fixtures' generated targets and ZIP archives. Keep logs local.

### Drift, limits and known gaps

- App versions, OS WebView, compiler, dependencies, session state and APFS allocation can change. Directory and memory figures are from the same machine, not identical workloads across apps.
- Minimal samples have no real Arca desktop engine. There is no matched Electron minimal app, no Windows measurement, no timing to first painted frame, no GPUI frame-rate measurement, and no Korean input regression run. Report all of those as **Unverified**, not zeros.
- Per-app running footprint does not capture memory in unattributed system daemons, CPU or battery impact. Unrelated resident WebKit helpers were excluded; GPUI counted only its own executable. The [fixture windows overlapped](evidence/frameworks/sample-attribution.txt). Repeat one workload at a time with matching focus and visibility. The OS process-accounting API used for the test is not part of Arca's product API.
- No speed multiplier or promised production size/memory range survives as a finding. The initial Tauri short-buffer attempt was excluded from the measurement; its raw output stayed local.
