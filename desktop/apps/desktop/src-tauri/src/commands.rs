use serde::Serialize;
use tauri::{AppHandle, Wry};

#[derive(Serialize, specta::Type)]
struct AppInfo {
    version: String,
    build: String,
    identifier: String,
}

#[tauri::command]
#[specta::specta]
fn app_info(app: AppHandle) -> AppInfo {
    let version = app.package_info().version.to_string();
    let config = app.config();
    AppInfo {
        build: config
            .bundle
            .macos
            .bundle_version
            .clone()
            .unwrap_or_else(|| version.clone()),
        version,
        identifier: config.identifier.clone(),
    }
}

pub(crate) fn bindings() -> tauri_specta::Builder<Wry> {
    tauri_specta::Builder::new().commands(tauri_specta::collect_commands![app_info])
}

#[test]
#[ignore = "Run pnpm bindings to regenerate TypeScript bindings"]
fn export_bindings() {
    bindings()
        .export(
            specta_typescript::Typescript::default(),
            concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings.ts"),
        )
        .expect("Failed to export TypeScript bindings");
}
