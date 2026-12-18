const COMMANDS: &[&str] = &[
    "app_info",
    "sign_in_state",
    "start_sign_in",
    "check_again",
    "cancel_sign_in",
    "sign_out",
    "open_external_link",
    "copy_text",
    "browser_open_url",
    "relay_start_device_flow",
    "relay_poll_device_flow",
    "relay_cancel_device_flow",
    "relay_repositories",
    "relay_confirm_repository",
    "relay_restore_connection",
    "relay_disconnect",
    "relay_list_meetings",
    "relay_read_meeting",
    "harness_status",
    "harness_list_runs",
    "harness_create_run",
    "harness_get_run",
    "harness_post_message",
    "harness_stop_run",
    "harness_respond_approval",
    "harness_subscribe",
    "harness_unsubscribe",
    "recording_status",
    "recording_start",
    "recording_pause",
    "recording_resume",
    "recording_stop",
    "recording_recover",
    "chat_create_thread",
    "chat_send_message",
    "chat_list_threads",
    "chat_read_thread",
    "chat_delete_thread",
    #[cfg(feature = "e2e")]
    "security_evidence",
];

fn main() {
    use std::{env, fmt::Write, fs, path::PathBuf};

    // Tauri's default app permission generator reads a shared source directory.
    let file = PathBuf::from(env::var_os("OUT_DIR").expect("Missing Cargo output directory"))
        .join("arca-command-permissions.toml");
    let mut permissions = String::new();
    for command in COMMANDS {
        let identifier = command.replace('_', "-");
        writeln!(permissions, "[[permission]]\nidentifier = \"allow-{identifier}\"\ncommands.allow = [\"{command}\"]\n")
            .expect("Could not format the app permissions");
    }
    fs::write(&file, permissions).expect("Could not write the app permissions");
    let pattern = file
        .into_os_string()
        .into_string()
        .expect("The permissions path is not UTF-8")
        .leak();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().permissions_path_pattern(pattern)),
    )
    .expect("Failed to build the Arca Tauri configuration");
}
