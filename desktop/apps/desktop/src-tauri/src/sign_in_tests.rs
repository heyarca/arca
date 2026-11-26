use std::sync::atomic::{AtomicBool, Ordering};

use arca_core::secrets::{SecretStore, SecretStoreError};

use super::*;

struct RetryDelete(AtomicBool);

impl SecretStore for RetryDelete {
    fn get(&self, _: &str) -> Result<Option<String>, SecretStoreError> {
        Ok(None)
    }

    fn set(&self, _: &str, _: &str) -> Result<(), SecretStoreError> {
        panic!("Signing out does not write credentials")
    }

    fn delete(&self, _: &str) -> Result<(), SecretStoreError> {
        if self.0.swap(false, Ordering::SeqCst) {
            Err(SecretStoreError::Unavailable)
        } else {
            Ok(())
        }
    }
}

#[tokio::test]
async fn successful_sign_out_retry_clears_the_published_error() {
    let client = Arc::new(ArcaClient::new("http://127.0.0.1:4000").unwrap());
    let secrets = Arc::new(RetryDelete(AtomicBool::new(true)));
    let controller = SignIn::new("synthetic-profile", client.clone(), secrets.clone());
    assert_eq!(controller.restore().await.unwrap(), SignInState::Idle);
    let mut snapshot = SignInStateChanged {
        revision: 0,
        state: SignInState::Cancelled,
        error: None,
        relay_generation: 0,
        relay_configured: false,
    };
    let failed = controller.sign_out().await.map_err(sign_out_error);
    assert_eq!(controller.state(), SignInState::Cancelled);
    snapshot.error = snapshot.error_after(
        &snapshot.state,
        Operation::SignOut.report(&snapshot.state, &failed),
    );
    assert!(matches!(snapshot.error, Some(DesktopError::SignOut { .. })));

    let retry = controller.sign_out().await.map_err(sign_out_error);
    assert_eq!(retry, Ok(()));
    let report = Operation::SignOut.report(&snapshot.state, &retry);
    assert!(
        report.is_some(),
        "Success must explicitly clear the error before the phase changes"
    );
    let fresh = SignIn::new("synthetic-profile", client, secrets);
    assert_eq!(fresh.state(), SignInState::Idle);
    snapshot.error = snapshot.error_after(&fresh.state(), report);
    assert!(snapshot.error.is_none());
}
