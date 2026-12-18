#[cfg(not(feature = "e2e"))]
use std::sync::atomic::{AtomicUsize, Ordering};

use arca_core::arca::BrowserSignInUrl;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use tauri::AppHandle;
#[cfg(feature = "e2e")]
use tauri::Manager;
#[cfg(not(feature = "e2e"))]
use tauri::{WebviewUrl, WebviewWindowBuilder};
use url::Url;

use crate::{commands::DesktopError, links::is_external_link};

pub(crate) fn open_sign_in(url: &BrowserSignInUrl) -> bool {
    with_native_url(url, |url| NSWorkspace::sharedWorkspace().openURL(url))
}

fn with_native_url(url: &BrowserSignInUrl, open: impl FnOnce(&NSURL) -> bool) -> bool {
    let address = NSString::from_str(url.as_url().as_str());
    NSURL::URLWithString(&address).is_some_and(|native_url| open(&native_url))
}

#[cfg(not(feature = "e2e"))]
const BROWSER_WINDOW_TITLE: &str = "Arca Browser";
#[cfg(not(feature = "e2e"))]
const BROWSER_WINDOW_WIDTH: f64 = 1024.0;
#[cfg(not(feature = "e2e"))]
const BROWSER_WINDOW_HEIGHT: f64 = 768.0;
#[cfg(not(feature = "e2e"))]
const BROWSER_WINDOW_MIN_WIDTH: f64 = 480.0;
#[cfg(not(feature = "e2e"))]
const BROWSER_WINDOW_MIN_HEIGHT: f64 = 360.0;
#[cfg(not(feature = "e2e"))]
static BROWSER_WINDOW_SEQUENCE: AtomicUsize = AtomicUsize::new(1);

/// Addresses a browser window may load: strictly https with the same
/// structural checks as external Markdown links.
pub(crate) fn browser_target(address: &str) -> Option<Url> {
    if !is_external_link(address) {
        return None;
    }
    Url::parse(address)
        .ok()
        .filter(|url| url.scheme() == "https")
}

#[cfg_attr(feature = "e2e", allow(dead_code))]
pub(crate) fn browser_window_label(sequence: usize) -> String {
    format!("browser-{sequence}")
}

/// External pages never load inside the main window; every accepted address
/// gets its own window, matching BrowserAgentWindow.present() in the Swift app.
#[cfg(not(feature = "e2e"))]
fn open_browser_window(app: &AppHandle, target: Url) -> Result<(), tauri::Error> {
    let sequence = BROWSER_WINDOW_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    WebviewWindowBuilder::new(
        app,
        browser_window_label(sequence),
        WebviewUrl::External(target),
    )
    .title(BROWSER_WINDOW_TITLE)
    .inner_size(BROWSER_WINDOW_WIDTH, BROWSER_WINDOW_HEIGHT)
    .min_inner_size(BROWSER_WINDOW_MIN_WIDTH, BROWSER_WINDOW_MIN_HEIGHT)
    .build()
    .map(|_| ())
}

/// Opens `url` in a dedicated browser window. Only https addresses are
/// accepted. The e2e build records the address instead of loading it.
#[tauri::command]
#[specta::specta]
pub(crate) fn browser_open_url(app: AppHandle, url: String) -> Result<(), DesktopError> {
    let Some(target) = browser_target(&url) else {
        return Err(DesktopError::InvalidLink);
    };
    #[cfg(feature = "e2e")]
    {
        app.state::<crate::security::Observer>()
            .opened(target.to_string());
        Ok(())
    }
    #[cfg(not(feature = "e2e"))]
    open_browser_window(&app, target).map_err(|_| DesktopError::BrowserWindow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_handoff_uses_an_in_process_workspace_url() {
        let synthetic = "http://127.0.0.1:4000/sign-in?proof=synthetic-only";
        let proof = BrowserSignInUrl::new(synthetic.parse().unwrap());
        let opened = with_native_url(&proof, |url| {
            assert_eq!(url.absoluteString().unwrap().to_string(), synthetic);
            false
        });
        assert!(!opened);
    }

    #[test]
    fn browser_windows_load_https_addresses_only() {
        for address in [
            "https://example.test/page?query=1#section",
            "https://10.0.0.1:8443/status",
            "https://[2001:db8::1]/",
            "https://예시.test/한글",
        ] {
            assert!(browser_target(address).is_some(), "{address}");
        }
        for address in [
            "http://example.test/",
            "http://127.0.0.1:4000/sign-in?proof=synthetic-only",
            "https:/example.test",
            "javascript:alert(1)",
            "file:///tmp/index.html",
            "data:text/plain,hello",
            "arca-desktop://main",
            "https://user@example.test/",
            "",
        ] {
            assert!(browser_target(address).is_none(), "{address}");
        }
    }

    #[test]
    fn browser_window_labels_are_distinct_and_prefixed() {
        assert_eq!(browser_window_label(1), "browser-1");
        assert_eq!(browser_window_label(27), "browser-27");
        assert_ne!(browser_window_label(1), browser_window_label(2));
    }
}
