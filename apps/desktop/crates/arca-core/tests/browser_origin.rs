use arca_core::{
    arca::{ArcaClient, ArcaError, ArcaServerClient, DEFAULT_ARCA_ORIGIN, DeviceCredential},
    secrets::MemorySecretStore,
    sign_in::{SignIn, SignInState},
    transport::InProcessTransport,
};
use std::sync::Arc;

#[tokio::test]
async fn browser_handoff_refuses_origins_that_would_canonicalize_with_the_proof() {
    let credential = DeviceCredential::parse("d1.fixture.fixture".into()).unwrap();
    let no_http = || InProcessTransport::new(|_| panic!("Unexpected network request"));
    // Google entry preserves query parameters when canonicalizing any host except localhost.
    for origin in [
        "https://arca-nine.vercel.app",
        "https://staging.example.test",
        "https://arca-the-zone-bio.vercel.app:444",
        "http://127.0.0.1:4174",
        "http://[::1]:4174",
    ] {
        let client = ArcaClient::with_transport(origin, no_http()).unwrap();
        assert!(matches!(
            client.browser_sign_in_url(&credential),
            Err(ArcaError::UnsupportedBrowserOrigin)
        ));
        let flow = SignIn::new(
            "fixture-profile",
            Arc::new(client),
            Arc::new(MemorySecretStore::default()),
        );
        assert!(matches!(
            flow.start().await,
            Err(ArcaError::UnsupportedBrowserOrigin)
        ));
        assert_eq!(flow.state(), SignInState::Idle);
    }
    for origin in [DEFAULT_ARCA_ORIGIN, "http://localhost:4174"] {
        let client = ArcaClient::with_transport(origin, no_http()).unwrap();
        let url = client.browser_sign_in_url(&credential).unwrap();
        assert_eq!(url.as_url().origin().ascii_serialization(), origin);
        assert!(!format!("{url:?}").contains("d1.fixture.fixture"));
    }
}
