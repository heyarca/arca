use arca_core::arca::ArcaError;
use arca_store::RelayError;
use serde::Serialize;
#[cfg(feature = "e2e")]
use tauri::Manager;
use tauri::{AppHandle, Wry};
#[cfg(not(feature = "e2e"))]
use tauri_plugin_clipboard_manager::ClipboardExt;
#[cfg(not(feature = "e2e"))]
use tauri_plugin_opener::OpenerExt;

use crate::{links::is_external_link, recording, relay, sign_in};

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum DesktopError {
    Arca {
        error: ArcaError,
    },
    SignOut {
        error: ArcaError,
    },
    SignOutRelay {
        error: RelayError,
    },
    OpenBrowser,
    InvalidLink,
    #[cfg_attr(feature = "e2e", allow(dead_code))]
    OpenExternalLink,
    #[cfg_attr(feature = "e2e", allow(dead_code))]
    ClipboardUnavailable,
    #[cfg_attr(feature = "e2e", allow(dead_code))]
    BrowserWindow,
}

impl From<ArcaError> for DesktopError {
    fn from(error: ArcaError) -> Self {
        Self::Arca { error }
    }
}

#[tauri::command]
#[specta::specta]
fn open_external_link(app: AppHandle, url: String) -> Result<(), DesktopError> {
    if !is_external_link(&url) {
        return Err(DesktopError::InvalidLink);
    }
    #[cfg(not(feature = "e2e"))]
    return app
        .opener()
        .open_url(url, None::<&str>)
        .map_err(|_| DesktopError::OpenExternalLink);
    #[cfg(feature = "e2e")]
    {
        app.state::<crate::security::Observer>().opened(url);
        Ok(())
    }
}

#[tauri::command]
#[specta::specta]
fn copy_text(app: AppHandle, text: String) -> Result<(), DesktopError> {
    #[cfg(not(feature = "e2e"))]
    return app
        .clipboard()
        .write_text(text)
        .map_err(|_| DesktopError::ClipboardUnavailable);
    #[cfg(feature = "e2e")]
    {
        app.state::<crate::security::Observer>().copied(text);
        Ok(())
    }
}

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
    tauri_specta::Builder::new()
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
        .commands(tauri_specta::collect_commands![
            app_info,
            sign_in::sign_in_state,
            sign_in::start_sign_in,
            sign_in::check_again,
            sign_in::cancel_sign_in,
            sign_in::sign_out,
            open_external_link,
            copy_text,
            crate::browser::browser_open_url,
            relay::relay_start_device_flow,
            relay::relay_poll_device_flow,
            relay::relay_cancel_device_flow,
            relay::relay_repositories,
            relay::relay_confirm_repository,
            relay::relay_restore_connection,
            relay::relay_disconnect,
            relay::relay_list_meetings,
            relay::relay_read_meeting,
            crate::memory::memory_list_nodes,
            crate::memory::memory_add_node,
            crate::memory::memory_forget_node,
            crate::memory::memory_search,
            crate::profile::cloud::profile_get,
            crate::profile::cloud::profile_save,
            crate::profile::cloud::connect_list_cards,
            crate::profile::cloud::people_list,
            crate::harness::harness_status,
            crate::harness::harness_list_runs,
            crate::harness::harness_create_run,
            crate::harness::harness_get_run,
            crate::harness::harness_post_message,
            crate::harness::harness_stop_run,
            crate::harness::harness_respond_approval,
            crate::harness::harness_subscribe,
            crate::harness::harness_unsubscribe,
            recording::recording_status,
            recording::recording_start,
            recording::recording_pause,
            recording::recording_resume,
            recording::recording_stop,
            recording::recording_recover,
            crate::chat::chat_create_thread,
            crate::chat::chat_send_message,
            crate::chat::chat_list_threads,
            crate::chat::chat_read_thread,
            crate::chat::chat_delete_thread,
        ])
        // Harness run event sequences are u64; they stay far below the number precision limit.
        .dangerously_cast_bigints_to_number()
        .events(tauri_specta::collect_events![
            sign_in::SignInStateChanged,
            recording::RecordingStateChanged
        ])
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

#[cfg(test)]
mod tests {
    use arca_core::{arca::ArcaEndpoint, secrets::SecretStoreError, transport::HttpError};
    use serde_json::Value;

    use super::*;

    #[test]
    fn command_and_event_errors_expose_only_safe_metadata() {
        let arca_errors = [
            ArcaError::InvalidOrigin,
            ArcaError::UnsupportedBrowserOrigin,
            ArcaError::AccountChanged,
            ArcaError::SignOutWhileSaving,
            ArcaError::Http {
                error: HttpError::MethodNotAllowed {
                    method: "POST".into(),
                },
            },
            ArcaError::Http {
                error: HttpError::ClientInitialization,
            },
            ArcaError::Http {
                error: HttpError::RequestFailed,
            },
            ArcaError::Http {
                error: HttpError::ResponseTooLarge,
            },
            ArcaError::Server {
                endpoint: ArcaEndpoint::Me,
                status: 401,
            },
            ArcaError::InvalidResponse {
                endpoint: ArcaEndpoint::MintDevice,
            },
            ArcaError::InvalidCredential,
            ArcaError::SecretStore {
                error: SecretStoreError::Unavailable,
            },
        ];
        let command_errors = arca_errors.into_iter().map(DesktopError::from).chain([
            DesktopError::SignOut {
                error: SecretStoreError::Unavailable.into(),
            },
            DesktopError::SignOutRelay {
                error: RelayError::Persistence,
            },
            DesktopError::OpenBrowser,
            DesktopError::InvalidLink,
            DesktopError::OpenExternalLink,
            DesktopError::ClipboardUnavailable,
            DesktopError::BrowserWindow,
        ]);
        for error in command_errors {
            assert_safe(&serde_json::to_value(error).unwrap());
        }
    }

    fn assert_safe(value: &Value) {
        match value {
            Value::Object(fields) => {
                for (name, value) in fields {
                    assert!(
                        ["kind", "error", "method", "endpoint", "status"].contains(&name.as_str())
                    );
                    assert_safe(value);
                }
            }
            Value::String(value) => {
                assert!(!value.contains("://"));
                assert!(!value.contains(['/', '?', '#', '=', ':', '\r', '\n']));
                assert!(!value.starts_with("d1."));
                assert!(!value.to_ascii_lowercase().contains("authorization"));
            }
            Value::Number(_) => {}
            _ => panic!("Unexpected IPC error metadata"),
        }
    }
}
