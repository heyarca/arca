use arca_core::arca::BrowserSignInUrl;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

pub(crate) fn open_sign_in(url: &BrowserSignInUrl) -> bool {
    with_native_url(url, |url| NSWorkspace::sharedWorkspace().openURL(url))
}

fn with_native_url(url: &BrowserSignInUrl, open: impl FnOnce(&NSURL) -> bool) -> bool {
    let address = NSString::from_str(url.as_url().as_str());
    NSURL::URLWithString(&address).is_some_and(|native_url| open(&native_url))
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
}
