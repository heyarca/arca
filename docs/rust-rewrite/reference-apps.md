# Reference apps for the Rust and Tauri v2 desktop plan

**Anarlog is the closest source reference for Arca’s Rust core and Tauri v2 desktop; Hark Pro independently proves that a similar chat-and-project product ships a Tauri v2 Mac app.** Cap and Spacedrive show why source, licenses, and installer measurements must be tied to a specific release. The desktop stack decision is already made; iOS and Apple Watch stay SwiftUI. Research cutoff: 2026-11-27 KST.

## Hark

**Hark Pro is a verified Tauri v2 product on macOS.** The publisher is Hark Labs Inc. Its [home page](https://hark.com/) describes chat, persistent memory, and Projects. The [iPhone/iPad App Store listing](https://apps.apple.com/us/app/hark-pro/id6772362941) and [Google Play listing](https://play.google.com/store/apps/details?id=com.hark.android) are separate products from the [macOS download](https://hark.com/mac).

| Signal | Read-only inspection of the official [Hark DMG](https://assets.hark.com/desktop/stable/Hark.dmg) |
| --- | --- |
| Bundle | `com.harklabs.hark.mac`, version `0.1.24`, minimum macOS `14.0` from `Contents/Info.plist` |
| Executable | Universal `x86_64` + `arm64`; `hark-desktop` is 51,751,376 bytes |
| Framework | Mach-O strings include `tauri-2.12.1`, `tauri-runtime-wry-2.12.1`, and `wry-0.57.0`. `otool -L` lists the system `WebKit.framework`. There is no `Contents/Frameworks` directory. |
| Download and bundle size | DMG: 20,936,522 bytes (19.97 MiB). Mounted `.app`: 53,164 KiB allocated (`du -sk`, 51.92 MiB); this is not its transfer size. |

This is packaging evidence, not a startup, rendering, or motion benchmark. Hark is a useful design reference for testing chat and project transitions, but **Unverified:** the reported motion difference, the UI stack on mobile, and an official public source repository. The size does not tell us what is bundled versus loaded later. Do not assume Arca can match it.

## Public source references

### Hyprnote

**Closest direct match: Anarlog, formerly Hyprnote.** The [old GitHub URL](https://github.com/fastrepl/hyprnote) redirects to [fastrepl/anarlog](https://github.com/fastrepl/anarlog). Its [README](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/README.md#L1-L5) says Fastrepl is also building [Char](https://char.com/), which is not this codebase. The [release](https://github.com/fastrepl/anarlog/releases/tag/desktop_v1.4.36) is `desktop_v1.4.36`; source below is from that tag.

| Area | What the release source shows |
| --- | --- |
| License and reuse | [MIT](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/LICENSE#L1-L14) for community software. Retain the copyright and permission notice in copies or substantial portions. [Enterprise code](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/LICENSE.enterprise#L1-L16) is separately licensed; do not copy it into Arca. Check individual dependencies and model weights. |
| Tauri and layout | Tauri `2.11.5` and tauri-specta `2.0.0-rc.21` in [Cargo.lock](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/Cargo.lock). [Workspace map](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/README.md#L88-L102): React/TypeScript desktop in `apps/desktop`, portable capture, transcription and storage in `crates/`, capabilities in `plugins/`, shared TS in `packages/`. One Rust workspace supports several application surfaces. |
| macOS audio | `cpal` mic capture in [mic.rs](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/crates/audio-actual/src/mic.rs#L520-L560). `cidre` (in `audio-actual`) makes a mono global Core Audio process tap, then uses its UID to create a private aggregate device in [speaker/macos.rs](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/crates/audio-actual/src/speaker/macos.rs#L49-L84). This is not ScreenCaptureKit. |
| Windows audio | Same `cpal` mic adapter. `wasapi` opens the render endpoint for shared capture and follows device changes in [speaker/windows.rs](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/crates/audio-actual/src/speaker/windows.rs#L188-L245); [loopback setup](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/crates/audio-actual/src/speaker/windows.rs#L306-L348) shows the capture format and startup path. |
| Speech to text | [Separate transcription and intelligence providers](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/README.md#L66-L75). Managed cloud prefers Soniox 5; supported local routes include Soniqo and Apple Speech. The [local model registry](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/crates/local-model/src/lib.rs#L83-L131) also includes Whisper variants. Provider adapters such as Deepgram and Whisper.cpp are in [`crates/owhisper-client/src/adapter`](https://github.com/fastrepl/anarlog/tree/876e0a69af754dc74e921b6c225a8660a43d1e1a/crates/owhisper-client/src/adapter). The [local STT plugin](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/plugins/local-stt/src/lib.rs#L41-L72) exposes model discovery, download, and runtime startup. |
| Rust ↔ UI | [Transcription plugin](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/plugins/transcription/src/lib.rs#L150-L230) collects typed commands and events, uses the generated invoke handler, and mounts events. A [binding export test](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/plugins/transcription/src/lib.rs#L308-L323) writes the TypeScript API. |
| Mobile and Watch | Separate [Expo / React Native app](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/apps/mobile/package.json#L3-L12) builds a Rust bridge per target. The [workspace map](https://github.com/fastrepl/anarlog/blob/876e0a69af754dc74e921b6c225a8660a43d1e1a/README.md#L88-L98) lists a watchOS companion and mobile betas. This does not imply Tauri on mobile. |

[Release assets](https://github.com/fastrepl/anarlog/releases/tag/desktop_v1.4.36) (installers; separate checksums omitted):

| Asset | Bytes |
| --- | ---: |
| `anarlog-linux-aarch64.AppImage` | 369,801,736 |
| `anarlog-linux-aarch64.deb` | 331,575,868 |
| `anarlog-linux-x86_64.AppImage` | 382,183,928 |
| `anarlog-linux-x86_64.deb` | 341,740,488 |
| `anarlog-macos-aarch64.dmg` | 213,859,301 |
| `anarlog-macos-x86_64.dmg` | 181,174,631 |
| `anarlog-windows-x86_64-setup.exe` | 427,717,776 |

### Cap

[CapSoftware/Cap](https://github.com/CapSoftware/Cap) separates its screen recording and export engine from the shell. **Current Cap is not a Tauri UI precedent.** [The `cap-v0.6.3` README](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/README.md#L117-L125) describes native GPUI desktop. The older `cap-v0.5.9` used Tauri `2.8.5` per its [Cargo.lock](https://github.com/CapSoftware/Cap/blob/c6b83804d2e9fa8757b75268e573b8ff113141bb/Cargo.lock) and tauri-specta `2.0.0-rc.20` per its [manifest](https://github.com/CapSoftware/Cap/blob/c6b83804d2e9fa8757b75268e573b8ff113141bb/apps/desktop/src-tauri/Cargo.toml#L20-L28). In `cap-v0.6.3`, the name [`tauri.conf.json`](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/apps/desktop-gpui/tauri.conf.json#L1-L23) still appears in packaging; it does not identify the runtime UI.

| Area | What the `cap-v0.6.3` source shows |
| --- | --- |
| License and reuse | [AGPL v3 by default](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/LICENSE#L1-L12). The `cap-camera*` and `scap-*` crate families are explicit [MIT exceptions](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/licenses/LICENSE-MIT#L1-L19). For closed-source Arca, take ideas only from AGPL areas. Consider copying from an MIT crate only after checking the exact file, dependencies, and notices. |
| Layout | [Turborepo map](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/README.md#L156-L177): `apps/` has native desktop and Next.js web; `crates/` has capture, recording, rendering, export; `packages/` has shared JS/TS. The [desktop manifest](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/apps/desktop-gpui/Cargo.toml#L29-L59) links the Rust recording crates directly. |
| macOS audio | Shared [mic feed](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/crates/recording/src/feeds/microphone.rs#L1327-L1380) uses Cap's pinned [CPAL fork](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/Cargo.toml#L13-L17). System audio is a ScreenCaptureKit stream using `scap-screencapturekit`, not a Core Audio process tap on this recording path: [macOS recorder](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/crates/recording/src/sources/screen_capture/macos.rs#L281-L384). |
| Windows audio | Same `cpal` mic feed. Desktop graphics use `scap-direct3d`; system audio takes the default render endpoint and opens a `scap-cpal` loopback stream in [Windows audio setup](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/crates/recording/src/sources/screen_capture/windows.rs#L1224-L1284). The [MIT wrapper](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/crates/scap-cpal/src/lib.rs#L68-L102) opens a CPAL input stream on the chosen device. |
| Speech to text | Local captions and transcript editing using `whisper-rs` and `parakeet-rs`, with word timestamps; [transcription pipeline](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/apps/desktop-gpui/src/transcription.rs#L1-L23). The [manifest](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/apps/desktop-gpui/Cargo.toml#L287-L296) documents Whisper-only handling on Intel macOS. |
| Rust ↔ UI | Native Rust-to-Rust in current GPUI desktop, not a Tauri invoke bridge. In the older Tauri app, the [Tauri library](https://github.com/CapSoftware/Cap/blob/c6b83804d2e9fa8757b75268e573b8ff113141bb/apps/desktop/src-tauri/src/lib.rs) registers typed commands and events with tauri-specta. |
| Mobile | Separate [SwiftUI iPhone app](https://github.com/CapSoftware/Cap/blob/029aa29a4c1cebf66f585829aef5ff8dbbca908c/apps/mobile-ios/README.md#L1-L12) and `CapKit` Swift package, Live Activity, and ReplayKit extension. Public ship status for that iOS source and an Android equivalent are **Unverified**. |

[Latest release](https://github.com/CapSoftware/Cap/releases/tag/cap-v0.6.3) (`cap-v0.6.3`) has no attached files in GitHub's `assets[]`. The release notes link to CrabNebula; these sizes come from HTTP `206 Content-Range`, not GitHub:

| Asset | Bytes |
| --- | ---: |
| [`Cap_0.6.3_aarch64.dmg`](https://cdn.crabnebula.app/asset/01M767RNR00KBCE73YFN6Y7WQK) | 97,714,908 |
| [`Cap_0.6.3_x64.dmg`](https://cdn.crabnebula.app/asset/01M767VMABJC5GKYFH5874WX5W) | 108,611,504 |
| [`Cap_0.6.3_x64-setup.exe`](https://cdn.crabnebula.app/asset/01M76BCTEPV9EXZ6HTEV815B0P) | 135,474,320 |
| [`Cap_0.6.3_amd64.deb`](https://cdn.crabnebula.app/asset/01M768AXCBH9C5TJD3K8J3HG2N) | 97,677,360 |
| [`Cap_0.6.3_amd64.AppImage`](https://cdn.crabnebula.app/asset/01M768B4NZD7DHVSKG8TFY8QJB) | 133,097,976 |
| [`Cap-0.6.3-1.x86_64.rpm`](https://cdn.crabnebula.app/asset/01M768BBC5GK7QNVK4VMTQ4WDP) | 102,486,545 |
| [`cap-bin-0.6.3-1-x86_64.pkg.tar.zst`](https://cdn.crabnebula.app/asset/01M768BHNYQAR4GFAYVQMCNTNB) | 131,459,021 |

### Screenpipe

[screenpipe/screenpipe](https://github.com/screenpipe/screenpipe) is a close product reference for local capture and searchable history, but the current source is **source-available, not permissively licensed**. See the [latest GitHub desktop release](https://github.com/screenpipe/screenpipe/releases/tag/app-v2.7.153) (`app-v2.7.153`).

| Area | What the release source shows |
| --- | --- |
| License and reuse | [Screenpipe Commercial License](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/LICENSE.md#L21-L65). It grants limited free uses; commercial integration requires a paid Enterprise plan and a commercial license covering the use. Use as a reference for independently implemented patterns only. Do not assume older repo descriptions apply to this revision. |
| Tauri and layout | Tauri `=2.11.2` and tauri-specta `=2.0.0-rc.20` in the [desktop manifest](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/apps/screenpipe-app-tauri/src-tauri/Cargo.toml#L32-L85). [`apps/screenpipe-app-tauri`](https://github.com/screenpipe/screenpipe/tree/b2f787a8463478f8548f36a87204c8788ecf8b1a/apps/screenpipe-app-tauri) is the shell; the [`crates`](https://github.com/screenpipe/screenpipe/tree/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates) tree separates `screenpipe-audio`, `screenpipe-engine`, capture, SQLite, and events; [`packages`](https://github.com/screenpipe/screenpipe/tree/b2f787a8463478f8548f36a87204c8788ecf8b1a/packages) holds SDK, CLI packaging, and extension code. |
| macOS audio | The [audio manifest](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/Cargo.toml#L25-L31) pins Screenpipe's `cpal` fork. The [capture-device routing](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/src/core/device.rs#L424-L515) uses normal input for the microphone and the fork's `ScreenCaptureKit` host for system audio. The [builder](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/src/audio_manager/builder.rs#L116-L139) labels Core Audio taps optional; [tap code](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/src/core/process_tap/macos.rs#L809-L882) uses `cidre` for an exclusion-aware global stereo process tap. |
| Windows audio | CPAL microphone capture, with optional WASAPI AEC in the [stream path](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/src/core/stream.rs#L380-L526). [System capture follows the active WASAPI render endpoint](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/src/audio_manager/windows_output_follow.rs#L5-L29). The [per-process alternative](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/src/core/process_tap/windows.rs#L7-L25) requires build 20348 or newer; it does not substitute whole-system capture when meeting-only capture was requested. |
| Speech to text | [Release README](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/README.md#L257-L260) names local Whisper and cloud Deepgram. [Feature flags](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/crates/screenpipe-audio/Cargo.toml#L195-L216) add Parakeet and Qwen3-ASR paths via `audiopipe`, plus hardware-accelerated Whisper variants. This is not evidence all models ship on every platform. |
| Rust ↔ UI | The [command registry](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/apps/screenpipe-app-tauri/src-tauri/src/main.rs#L430-L456) backs invoke and [TypeScript binding generation](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/apps/screenpipe-app-tauri/src-tauri/src/specta_bindings.rs#L34-L81). Native actions also [emit Tauri events](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/apps/screenpipe-app-tauri/src-tauri/src/commands/native_actions.rs#L232-L289). The [README](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/README.md#L90-L99) lists the local REST API and JS SDK; not every UI request goes through Tauri IPC. |
| Mobile | [Supported platforms](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/README.md#L242-L250) lists desktop OSes. A shipped capture client for iOS, Android, or Apple Watch is **Unverified**. |

The GitHub release has no attached installers in `assets[]`. The [publisher's install page](https://screenpipe.com/how-to-install?download=1) uses a separate distribution endpoint, and the pinned [release upload script](https://github.com/screenpipe/screenpipe/blob/b2f787a8463478f8548f36a87204c8788ecf8b1a/.github/scripts/upload-release-artifacts.sh) sends files to separate storage. At capture time the publisher aliases below resolved to files named `2.7.153`, matching the GitHub tag version. Byte totals are from HTTP `206 Content-Range`:

| Asset name at snapshot (link follows latest) | Bytes |
| --- | ---: |
| [`screenpipe_2.7.153_arm64.dmg`](https://screenpipe.com/api/download?platform=macos-arm) | 181,018,879 |
| [`screenpipe_2.7.153_x64.dmg`](https://screenpipe.com/api/download?platform=macos-intel) | 170,144,290 |
| [`screenpipe_2.7.153_x64-setup.exe`](https://screenpipe.com/api/download?platform=windows) | 239,342,768 |
| [`screenpipe_2.7.153_arm64-setup.exe`](https://screenpipe.com/api/download?platform=windows-arm) | 177,788,416 |
| [`screenpipe_2.7.153_amd64.AppImage`](https://screenpipe.com/api/download?platform=linux) | 186,788,344 |

### Spacedrive

[spacedriveapp/spacedrive](https://github.com/spacedriveapp/spacedrive) is a reference for a Rust engine serving more than one UI, not for audio. Keep two snapshots separate: GitHub's [latest non-prerelease](https://github.com/spacedriveapp/spacedrive/releases/tag/0.4.3) is `0.4.3`; the [nightly release](https://github.com/spacedriveapp/spacedrive/releases/tag/nightly) points to a newer rewrite. The rows below use `0.4.3` unless stated otherwise.

| Area | What the release source shows |
| --- | --- |
| License and reuse | [AGPL v3 at 0.4.3](https://github.com/spacedriveapp/spacedrive/blob/2ee62186a296115f825dbad43c9c2c35c6d10186/LICENSE#L1-L8): ideas only for closed-source Arca. The separate rewrite snapshot has [Apache License 2.0](https://github.com/spacedriveapp/spacedrive/blob/27748941c0a254718244bcf4ba30c5451e48eca6/LICENSE#L1-L7). Arca may evaluate code from that snapshot under its terms, including §4 license, change notices, and applicable attribution. Do not treat the newer root license as a blanket relicense of the older tag or third-party code. |
| Tauri and layout | [Tauri `2.0.6`](https://github.com/spacedriveapp/spacedrive/blob/2ee62186a296115f825dbad43c9c2c35c6d10186/apps/desktop/src-tauri/Cargo.toml#L55-L62) with React and TypeScript; [workspace map](https://github.com/spacedriveapp/spacedrive/blob/2ee62186a296115f825dbad43c9c2c35c6d10186/README.md#L86-L112) separates `core/` (filesystem, database, networking), shared Rust `crates/`, Tauri `apps/desktop`, `apps/mobile`, and TS `packages/client` / `packages/ui`. The [later rewrite workspace](https://github.com/spacedriveapp/spacedrive/blob/27748941c0a254718244bcf4ba30c5451e48eca6/Cargo.toml#L1-L25) includes Tauri and GPUI targets; a shipped GPUI desktop replacement is **Unverified**. |
| Mac and Windows audio / STT | Not applicable. The cited core is for files, not a microphone, system-audio capture, or speech-to-text engine. |
| Rust ↔ UI | [Tauri wrapper](https://github.com/spacedriveapp/spacedrive/blob/2ee62186a296115f825dbad43c9c2c35c6d10186/apps/desktop/src-tauri/src/main.rs#L188-L257) exposes native commands and a typed drop event with tauri-specta. The [core integration](https://github.com/spacedriveapp/spacedrive/blob/2ee62186a296115f825dbad43c9c2c35c6d10186/apps/desktop/src-tauri/src/main.rs#L269-L302) mounts a separate `rspc` Tauri plugin to reach the Rust core. |
| Mobile | Separate [React Native / Expo app source](https://github.com/spacedriveapp/spacedrive/blob/2ee62186a296115f825dbad43c9c2c35c6d10186/apps/mobile/package.json#L6-L47) for iOS and Android. Current mobile store distribution is **Unverified**. |

[Release assets](https://github.com/spacedriveapp/spacedrive/releases/tag/0.4.3) (desktop installers, not the updater archives, signatures, or frontend-only tarball):

| Asset | Bytes |
| --- | ---: |
| `Spacedrive-darwin-aarch64.dmg` | 83,734,297 |
| `Spacedrive-darwin-x86_64.dmg` | 89,883,866 |
| `Spacedrive-linux-x86_64.deb` | 89,520,954 |
| `Spacedrive-windows-x86_64.msi` | 91,103,232 |

## T3 Code desktop packaging

[T3 Code](https://github.com/pingdotgg/t3code) ships an **Electron** desktop shell. In the [desktop manifest](https://github.com/pingdotgg/t3code/blob/ca81b7b97a1c4b91e5ac25768d0f6629f37732fd/apps/desktop/package.json#L6-L43) for the [`v0.1.12` release](https://github.com/pingdotgg/t3code/releases/tag/v0.1.12), Electron `44.10.1`, `electron-builder` `26.16.1`, and `electron-updater` are declared dependencies. The [preload](https://github.com/pingdotgg/t3code/blob/ca81b7b97a1c4b91e5ac25768d0f6629f37732fd/apps/desktop/src/preload.ts#L103-L118) exposes a `desktopBridge` over IPC. This section concerns packaging only; the Electron shell is not part of Arca's T3 Code integration. See `docs/architecture/v3/ARCHITECTURE.md:7` at `553394c8` for the existing separation of T3 Orchestrator V2 from Harness v3.

[Release assets](https://github.com/pingdotgg/t3code/releases/tag/v0.1.12) (desktop installers; ZIPs, checksums, update manifests, blockmaps, and standalone `t3-*` archives excluded):

| Asset | Bytes |
| --- | ---: |
| `T3-Code-0.1.12-amd64.deb` | 209,475,484 |
| `T3-Code-0.1.12-arm64.deb` | 197,429,516 |
| `T3-Code-0.1.12-arm64.dmg` | 237,227,036 |
| `T3-Code-0.1.12-arm64.exe` | 369,233,456 |
| `T3-Code-0.1.12-x64.dmg` | 245,571,477 |
| `T3-Code-0.1.12-x64.exe` | 396,823,760 |
| `T3-Code-arm64.AppImage` | 247,483,203 |
| `T3-Code-x86_64.AppImage` | 255,860,306 |

The 237,227,036-byte T3 Code arm64 DMG and 20,936,522-byte Hark universal DMG show how far published download sizes can differ. They are different products, ship different payloads, and target different architecture sets; the difference is not an Electron overhead measurement.

## Pickle

[Pickle's official site](https://pickle.com/) and [App Store listing](https://apps.apple.com/us/app/pickle-your-personal-ai-agent/id6795790129) identify the official personal-agent app from Pickle Company. The official iOS app's implementation and any official desktop framework are **Unverified**.

[openpickle](https://github.com/junhoyeo/openpickle) is a distinct, unofficial native Rust desktop client, as stated in its [README](https://github.com/junhoyeo/openpickle/blob/1cec4c3207718fc12c7b03b45f3a614895802d4e/README.md#L1-L16). Its [manifest](https://github.com/junhoyeo/openpickle/blob/1cec4c3207718fc12c7b03b45f3a614895802d4e/crates/openpickle-desktop/Cargo.toml#L14-L20) declares GPUI `0.2.2` and the repo is [MIT](https://github.com/junhoyeo/openpickle/blob/1cec4c3207718fc12c7b03b45f3a614895802d4e/LICENSE#L1-L17). It is evidence for openpickle only, not for the official Pickle stacks. Do not adopt a third-party app's private network behavior as an Arca dependency.

## What Arca should copy

- **Put the Rust core and desktop shell in `desktop/`, but keep their responsibilities separate.** Follow Anarlog's split between the React/Tauri app, portable Rust crates, and the app-facing adapter. Give `desktop/` its own Cargo workspace and pnpm workspace. Keep the existing web root and SwiftUI surfaces independent, as Cap does for its SwiftUI iPhone app.
- **Use the audio adapters proven in a meeting app.** Evaluate Anarlog's MIT `cpal` input, `cidre` process tap, and `wasapi` output adapter. Keep mic/system capture separate behind Rust interfaces. Test endpoint switches, permission loss, and requested capture scope before enabling a fallback. Screenpipe's scoped-tap handling is a design reference, not code to copy.
- **Keep the invoke and event interface typed and small.** Use Anarlog's tauri-specta plugin as a model for call/response commands, session-state events, and a TS binding check. Do not send raw audio over that bridge. Keep provider selection and transcription routing in the Rust core.
- **Test interaction quality and packaging independently.** Evaluate chat, projects, streaming updates and first-run flows separately. Measure Arca's own signed installer, installed bundle, memory, cold start, and interaction responsiveness separately. Keep a release manifest with architecture, version, bytes, and checksum for each installer, as Anarlog's release publishes per-asset checksums.

## What to avoid

- **Do not infer a UI stack from a filename, a store listing, or an app-family name.** Current Cap retains `tauri.conf.json` but ships GPUI. Hark's binary proves Tauri on macOS only. OpenPickle's GPUI source says nothing about Pickle Company's official app.
- **Do not copy code on the strength of a repository label.** Screenpipe is commercial source-available; Cap's exceptions and Spacedrive's license vary by file or revision. Record the exact commit, license, and dependencies for any vendored code. Apply that check to model weights too.
- **Do not treat transfer size as runtime efficiency.** T3 Code, Hark, Cap, and Anarlog are not matched workloads, and may carry very different runtimes, media assets, or models. A genuine Arca target must come from measurements with the same platform and feature set.
- **Do not port other applications' architecture wholesale.** Do not adopt Spacedrive's duplicate transport or T3 Code's Electron UI merely to use T3 Orchestrator V2. Keep Harness v3's storage and process boundaries intact (`docs/architecture/v3/ARCHITECTURE.md:7,26` and `docs/architecture/v3/MEMORY-ENGINE.md:3,11` at `553394c8`).

## Replication Appendix

An independent reader with the same public access can recreate the asset and source checks. This is not a performance benchmark.

**Access required:** Public project repos and release APIs, `gh`, `git`, `jq`, `curl`, Python with `httpx` for the metadata example, and macOS command-line tools for the Hark bundle. No product account is needed. Use a fresh scratch directory.

**Snapshot date:** 2026-11-27 KST. Captured from public services on 2026-11-26 UTC.

**Published evidence:** [Hark DMG size and SHA-256](evidence/reference-apps/hark-dmg-size-sha.txt), [Hark bundle metadata](evidence/reference-apps/hark-bundle-metadata.txt), [Hark binary markers](evidence/reference-apps/hark-strings-proof.txt), [Screenpipe CDN byte totals](evidence/reference-apps/screenpipe-cdn-range-redacted.json), and [independent cross-check of all 31 installer table rows](evidence/reference-apps/asset-checks.tsv).

Bulky raw logs stayed local; only sanitized extracts are published here.

### Signal definitions

| Signal | What it proves | What it does not prove |
| --- | --- | --- |
| Release API `tag_name`, `assets[].name`, `assets[].size` | Files the publisher attaches to the latest non-prerelease, and their exact byte lengths. | Product distribution may be elsewhere. Zero GitHub assets does not mean no installer. |
| HTTP `206 Content-Range: bytes 0-0/N` | Full installer size `N` from a one-byte request to the vendor endpoint. | Alias stability, installed size, or binary equivalence beyond a matching version in the filename. |
| Hark Mach-O strings, linkage, `Info.plist` | Tauri and Wry versions in the inspected binary, architectures, bundle identity, and SDK linkage. | The full source, client internals, a mobile stack, or speed. |
| Hark `stat -f '%z'` vs. `du -sk` | Compressed DMG bytes vs. on-disk blocks for the mounted app. | Memory use or installed footprint on a different filesystem. |

**Outcome sensitivity:** Looking only at GitHub's attached assets would miss Cap and Screenpipe's installer sizes. Looking only at `tauri.conf.json` would misclassify Cap's current UI. Using Spacedrive's newest root license for the older Tauri release would incorrectly suggest the older code is Apache-licensed.

### Verbatim queries and commands

**Latest GitHub releases.** Keep the raw API responses or retain the shown fields with the command's `--jq` option. Source paths in the body link to immutable commits. To reproduce this snapshot after drift, replace `releases/latest` with `releases/tags/<tag>` from the body.

```sh
gh api repos/fastrepl/anarlog/releases/latest > hyprnote-release.json
gh api repos/CapSoftware/Cap/releases/latest > cap-release.json
gh api repos/screenpipe/screenpipe/releases/latest > screenpipe-release.json
gh api repos/spacedriveapp/spacedrive/releases/latest > spacedrive-release.json
gh api repos/pingdotgg/t3code/releases/latest > t3code-release.json
jq '{tag_name,published_at,assets:[.assets[] | {name,size}]}' \
  hyprnote-release.json cap-release.json screenpipe-release.json spacedrive-release.json t3code-release.json
# Run in a clone of each repo. Read LICENSE (LICENSE.md in Screenpipe) and
# the linked Cargo.lock, Cargo.toml, source files, package.json, and README.
git fetch --filter=blob:none --depth 1 origin "refs/tags/$TAG"
git rev-parse 'FETCH_HEAD^{commit}'
git ls-tree -r --name-only FETCH_HEAD
git show "FETCH_HEAD:$SOURCE_PATH"
```

**Cap mirrored installers.** Query the links embedded in the latest release notes rather than a website link that may point to a different release. Repeat the one-byte command for each URL in `DOWNLOADS_JSON`; use the asset ID or target as a unique log suffix. Save `Content-Disposition` for the filename and `Content-Range` for the size.

```sh
jq -r '.body' cap-release.json | sed -n 's/^<!-- DOWNLOADS_JSON \(.*\) -->$/\1/p'
curl --fail --silent --show-error --proto '=https' --range 0-0 --max-filesize 1048576 --max-time 15 \
  -D cap-arm64-range.txt -o /dev/null 'https://cdn.crabnebula.app/asset/01M767RNR00KBCE73YFN6Y7WQK'
```

**Screenpipe mirrored installers.** These aliases redirect to temporary signed URLs. Use `GET`, not `HEAD`, and do not record any signed query values. For each response, read the path basename and `Content-Range`, without downloading the file.

```python
from pathlib import Path
from urllib.parse import urlparse
import httpx

platforms = ['macos-arm', 'macos-intel', 'windows', 'windows-arm', 'linux']
with httpx.Client(timeout=12) as client:
    for platform in platforms:
        url = 'https://screenpipe.com/api/download?platform=' + platform
        with client.stream('GET', url, follow_redirects=True,
                           headers={'Range': 'bytes=0-0', 'Cache-Control': 'no-cache'}) as res:
            print(platform, [x.status_code for x in res.history], res.status_code,
                  Path(urlparse(str(res.url)).path).name, res.headers.get('content-range'))
```

**Hark.** The official [Mac page](https://hark.com/mac) shows the direct DMG link when requested with a macOS browser user agent. Inspect it read-only. `codesign -dv` displays signing metadata; it is not an execution step or a signature validation command.

```sh
curl --fail --location --silent --show-error --dump-header hark-dmg-http.txt \
  -o Hark.dmg https://assets.hark.com/desktop/stable/Hark.dmg
stat -f '%z %N' Hark.dmg
shasum -a 256 Hark.dmg
hdiutil attach -readonly -nobrowse -plist Hark.dmg > hark-attach.plist
# Use the mount-point recorded in hark-attach.plist for this download.
cd '/Volumes/Hark Installer/Hark.app'
du -sk .
stat -f '%z %N' Contents/MacOS/hark-desktop
file Contents/MacOS/*
ls -la Contents/Frameworks
plutil -p Contents/Info.plist
otool -L Contents/MacOS/hark-desktop
codesign -dv --verbose=2 .
strings -a Contents/MacOS/hark-desktop | \
  grep -Eo '(tauri-runtime(-wry)?|tauri|wry|tao)-[0-9]+\.[0-9]+\.[0-9]+' | sort -u
cd -
hdiutil detach '/Volumes/Hark Installer'
rm Hark.dmg
```

The snapshot's Hark DMG SHA-256 is `77d44e3cf454319d65abbc9da5149d4014dc2546e538a5f270ec9b5170a68e83`. The published Hark extracts contain only public bundle metadata and the relevant framework markers. No downloaded installer or mounted app was executed.

### Derivation pseudocode

```text
BYTES_PER_KIB = 1024
BYTES_PER_MIB = 1024 * 1024
installer_bytes = release_asset.size OR integer(after_last_slash(content_range))
Hark_DMG_MiB = round(DMG_stat_bytes / BYTES_PER_MIB, 2)
Hark_allocated_bundle_MiB = round(bundle_du_KiB * BYTES_PER_KIB / BYTES_PER_MIB, 2)
```

### Rebuild command

No artifact build applies. The source of record is this Markdown. Re-run the queries above; compare the asset totals and Hark hash to the matching versions, then compare each claim to its pinned source. From the Arca checkout, `git diff --no-index --check /dev/null docs/rust-rewrite/reference-apps.md` checks the whitespace of the untracked document (a clean check emits no whitespace findings).

### Drift, limits, and known gaps

- Vendor aliases, release channels, and App Store descriptions move. Release tags and pinned blobs separate licensed source snapshots from latest public binary metadata.
- No downloaded applications were run. No memory, startup, motion, power, STT accuracy, or reliability measurements were made. Different installer formats, feature sets, architectures, and model bundles prevent framework-only size comparisons.
- Hark's official public source and mobile framework, official Pickle implementation, current Cap iOS and Spacedrive mobile store availability, Screenpipe mobile capture, and a shipped Spacedrive GPUI replacement remain unverified. Source paths demonstrate implemented code, not that every customer build includes each option.
