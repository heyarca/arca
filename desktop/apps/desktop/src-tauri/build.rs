fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "app_info",
            "sign_in_state",
            "start_sign_in",
            "check_again",
            "cancel_sign_in",
            "sign_out",
            "open_external_link",
            "copy_text",
        ]),
    ))
    .expect("Failed to build the Arca Tauri configuration");
}
