#[cfg(feature = "e2e")]
use tauri::Manager;
use tauri::{AppHandle, WebviewWindowBuilder, webview::NewWindowResponse};
use url::Url;

const MAIN: &str = "main";
const DEV_ORIGIN: &str = "http://127.0.0.1:1420";
const BUNDLED_ORIGIN: &str = "tauri://localhost";

pub(crate) fn create_main_window(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let config = app.config();
    let window = config
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN)
        .filter(|window| !window.create)
        .ok_or("The main window must be created with the native navigation policy.")?;
    let origin = Url::parse(if tauri::is_dev() {
        DEV_ORIGIN
    } else {
        BUNDLED_ORIGIN
    })?;
    #[cfg(feature = "e2e")]
    let observer = app.state::<crate::security::Observer>().inner().clone();
    #[cfg(feature = "e2e")]
    let window_requests = observer.clone();
    #[cfg(feature = "e2e")]
    let asset_requests = observer.clone();
    let builder = WebviewWindowBuilder::from_config(app, window)?
        .on_navigation(move |destination| {
            let allowed = allows_navigation(&origin, destination);
            #[cfg(feature = "e2e")]
            if !allowed {
                observer.blocked_navigation(destination);
            }
            allowed
        })
        .on_new_window(move |_destination, _| {
            #[cfg(feature = "e2e")]
            window_requests.blocked_window(&_destination);
            NewWindowResponse::Deny
        });
    #[cfg(feature = "e2e")]
    let builder = builder.on_web_resource_request(move |request, response| {
        if matches!(request.uri().path(), "" | "/" | "/index.html") {
            asset_requests.capture_csp(response.headers());
        }
    });
    builder.build()?;
    Ok(())
}

fn allows_navigation(origin: &Url, destination: &Url) -> bool {
    destination.scheme() == origin.scheme()
        && destination.host_str() == origin.host_str()
        && destination.port_or_known_default() == origin.port_or_known_default()
        && destination.username().is_empty()
        && destination.password().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_asset_or_development_origin_is_allowed() {
        for allowed in [BUNDLED_ORIGIN, DEV_ORIGIN] {
            let origin = Url::parse(allowed).unwrap();
            let own_page = origin.join("/index.html?route=library#notes").unwrap();
            assert!(allows_navigation(&origin, &own_page));
            for blocked in [
                "about:blank",
                "javascript:void(0)",
                "https://example.test/",
                "file:///tmp/index.html",
                "tauri://untrusted/",
                "tauri://localhost:1420/",
                "tauri://user@localhost/",
                "https://127.0.0.1:1420/",
                "http://127.0.0.1:1421/",
                "http://localhost:1420/",
            ] {
                assert!(
                    !allows_navigation(&origin, &Url::parse(blocked).unwrap()),
                    "{blocked}"
                );
            }
        }
    }
}
