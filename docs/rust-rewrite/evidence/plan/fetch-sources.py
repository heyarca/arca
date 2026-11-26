"""Re-fetch the public sources used by docs/rust-rewrite/porting-plan.md.
Run: uv run --with httpx python fetch-sources.py   (writes ./sources/ and ./source-fetch.tsv)
No authentication. Read-only GET requests."""
import asyncio, hashlib, pathlib, time, httpx
URLS = {
 "apple-capturing-system-audio.json": "https://developer.apple.com/tutorials/data/documentation/coreaudio/capturing-system-audio-with-core-audio-taps.json",
 "apple-nsaudiocapture.json": "https://developer.apple.com/tutorials/data/documentation/bundleresources/information-property-list/nsaudiocaptureusagedescription.json",
 "apple-processtap.json": "https://developer.apple.com/tutorials/data/documentation/coreaudio/audiohardwarecreateprocesstap(_:_:).json",
 "apple-sfspeechrecognizer.json": "https://developer.apple.com/tutorials/data/documentation/speech/sfspeechrecognizer.json",
 "apple-speechanalyzer.json": "https://developer.apple.com/tutorials/data/documentation/speech/speechanalyzer.json",
 "crates-cidre.jsonl": "https://index.crates.io/ci/dr/cidre",
 "crates-cpal.jsonl": "https://index.crates.io/cp/al/cpal",
 "crates-keyring.jsonl": "https://index.crates.io/ke/yr/keyring",
 "crates-objc2-core-audio.jsonl": "https://index.crates.io/ob/jc/objc2-core-audio",
 "crates-objc2-speech.jsonl": "https://index.crates.io/ob/jc/objc2-speech",
 "crates-rusqlite.jsonl": "https://index.crates.io/ru/sq/rusqlite",
 "crates-specta.jsonl": "https://index.crates.io/sp/ec/specta",
 "crates-sqlite-vec.jsonl": "https://index.crates.io/sq/li/sqlite-vec",
 "crates-swift-rs.jsonl": "https://index.crates.io/sw/if/swift-rs",
 "crates-tauri-cli.jsonl": "https://index.crates.io/ta/ur/tauri-cli",
 "crates-tauri-plugin-updater.jsonl": "https://index.crates.io/ta/ur/tauri-plugin-updater",
 "crates-tauri-specta.jsonl": "https://index.crates.io/ta/ur/tauri-specta",
 "crates-tauri.jsonl": "https://index.crates.io/ta/ur/tauri",
 "crates-uniffi.jsonl": "https://index.crates.io/un/if/uniffi",
 "crates-wasapi.jsonl": "https://index.crates.io/wa/sa/wasapi",
 "crates-whisper-rs.jsonl": "https://index.crates.io/wh/is/whisper-rs",
 "keyring-readme.md": "https://raw.githubusercontent.com/open-source-cooperative/keyring-rs/main/README.md",
 "sqlite-vec-rust.md": "https://raw.githubusercontent.com/asg017/sqlite-vec/main/site/using/rust.md",
 "tauri-calling-rust.html": "https://v2.tauri.app/develop/calling-rust/",
 "tauri-cargo-2.12.7.toml": "https://raw.githubusercontent.com/tauri-apps/tauri/tauri-v2.12.7/crates/tauri/Cargo.toml",
 "tauri-mocking.html": "https://v2.tauri.app/develop/tests/mocking/",
 "tauri-sign-macos.html": "https://v2.tauri.app/distribute/sign/macos/",
 "tauri-specta-readme.md": "https://raw.githubusercontent.com/specta-rs/tauri-specta/main/README.md",
 "tauri-tests.html": "https://v2.tauri.app/develop/tests/",
 "tauri-updater.html": "https://v2.tauri.app/plugin/updater/",
 "tauri-webdriver.html": "https://v2.tauri.app/develop/tests/webdriver/",
 "uniffi-readme.md": "https://raw.githubusercontent.com/mozilla/uniffi-rs/main/README.md",
 "apple-audio-input-entitlement.json": "https://developer.apple.com/tutorials/data/documentation/bundleresources/entitlements/com.apple.security.device.audio-input.json",
 "apple-hardened-runtime.json": "https://developer.apple.com/tutorials/data/documentation/security/hardened-runtime.json",
 "apple-keychain-access-groups.json": "https://developer.apple.com/tutorials/data/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps.json",
 "apple-keychain.json": "https://developer.apple.com/tutorials/data/documentation/security/keychain-services.json",
 "cratesio-cidre.json": "https://crates.io/api/v1/crates/cidre",
 "cratesio-cpal.json": "https://crates.io/api/v1/crates/cpal",
 "cratesio-keyring.json": "https://crates.io/api/v1/crates/keyring",
 "cratesio-objc2-core-audio.json": "https://crates.io/api/v1/crates/objc2-core-audio",
 "cratesio-objc2-speech.json": "https://crates.io/api/v1/crates/objc2-speech",
 "cratesio-rusqlite.json": "https://crates.io/api/v1/crates/rusqlite",
 "cratesio-specta.json": "https://crates.io/api/v1/crates/specta",
 "cratesio-sqlite-vec.json": "https://crates.io/api/v1/crates/sqlite-vec",
 "cratesio-swift-rs.json": "https://crates.io/api/v1/crates/swift-rs",
 "cratesio-tauri-plugin-updater.json": "https://crates.io/api/v1/crates/tauri-plugin-updater",
 "cratesio-tauri-specta.json": "https://crates.io/api/v1/crates/tauri-specta",
 "cratesio-tauri.json": "https://crates.io/api/v1/crates/tauri",
 "cratesio-uniffi.json": "https://crates.io/api/v1/crates/uniffi",
 "cratesio-wasapi.json": "https://crates.io/api/v1/crates/wasapi",
 "cratesio-whisper-rs.json": "https://crates.io/api/v1/crates/whisper-rs",
 "libsqlite3-sys-build.rs": "https://raw.githubusercontent.com/rusqlite/rusqlite/master/libsqlite3-sys/build.rs",
 "ms-credman.html": "https://learn.microsoft.com/en-us/windows/win32/secauthn/credentials-management",
 "tauri-calling-frontend.html": "https://v2.tauri.app/develop/calling-frontend/",
 "tauri-macos-bundle.html": "https://v2.tauri.app/distribute/macos-application-bundle/",
 "tauri-sidecar.html": "https://v2.tauri.app/develop/sidecar/",
 "wdio-plugin-setup.html": "https://webdriver.io/docs/desktop-testing/tauri/plugin-setup",
 "wdio-tauri.html": "https://webdriver.io/docs/desktop-testing/tauri",
 "crates-tauri-plugin-wdio-webdriver.jsonl": "https://index.crates.io/ta/ur/tauri-plugin-wdio-webdriver",
 "crates-tauri-plugin-wdio.jsonl": "https://index.crates.io/ta/ur/tauri-plugin-wdio",
 "cratesio-tauri-plugin-wdio.json": "https://crates.io/api/v1/crates/tauri-plugin-wdio",
 "npm-tauri-api.json": "https://registry.npmjs.org/@tauri-apps/api/latest",
 "npm-tauri-cli.json": "https://registry.npmjs.org/@tauri-apps/cli/latest",
 "npm-wdio-tauri-service.json": "https://registry.npmjs.org/@wdio/tauri-service/latest",
 "tauri-capabilities.html": "https://v2.tauri.app/security/capabilities/",
 "tauri-deep-linking.html": "https://v2.tauri.app/plugin/deep-linking/",
 "apple-notarizing.json": "https://developer.apple.com/tutorials/data/documentation/security/notarizing-macos-software-before-distribution.json",
 "apple-notary-custom.json": "https://developer.apple.com/tutorials/data/documentation/security/customizing-the-notarization-workflow.json",
 "cratesio-libsqlite3-sys.json": "https://crates.io/api/v1/crates/libsqlite3-sys",
 "cratesio-tauri-cli.json": "https://crates.io/api/v1/crates/tauri-cli",
 "cratesio-tauri-plugin-wdio-webdriver.json": "https://crates.io/api/v1/crates/tauri-plugin-wdio-webdriver",
 "npm-tauri-api-full.json": "https://registry.npmjs.org/@tauri-apps/api",
 "npm-tauri-cli-full.json": "https://registry.npmjs.org/@tauri-apps/cli",
 "npm-wdio-tauri-service-full.json": "https://registry.npmjs.org/@wdio/tauri-service",
 "rustup-overrides.html": "https://rust-lang.github.io/rustup/overrides.html",
 "crates-libsqlite3-sys.jsonl": "https://index.crates.io/li/bs/libsqlite3-sys"
}
async def main():
    out = pathlib.Path("sources"); out.mkdir(exist_ok=True); rows = []
    async with httpx.AsyncClient(timeout=20, follow_redirects=True, headers={"User-Agent": "Mozilla/5.0 (Macintosh) research-fetch"}) as c:
        async def one(name, url):
            r = await c.get(url); (out/name).write_bytes(r.content)
            rows.append((name, r.status_code, str(r.url), len(r.content), hashlib.sha256(r.content).hexdigest()[:16]))
        await asyncio.gather(*(one(n, u) for n, u in URLS.items()))
    with open("source-fetch.tsv", "w") as f:
        f.write("fetched_at_utc\t" + time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()) + "\nname\tstatus\tfinal_url\tbytes\tsha256_16\n")
        for r in sorted(rows): f.write("\t".join(map(str, r)) + "\n")
asyncio.run(main())
