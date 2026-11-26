//! Bearer-token authentication for callers on this machine. The token is the caller secret
//! from the macOS Keychain; comparison runs in constant time.

use arca_harness_api::{Authenticator, HarnessError, UserId};
use async_trait::async_trait;
use subtle::ConstantTimeEq;

use crate::secret::CallerSecret;

#[derive(Debug)]
pub struct LocalAuthenticator {
    user_id: UserId,
    secret: CallerSecret,
}

impl LocalAuthenticator {
    pub fn new(user_id: UserId, secret: CallerSecret) -> Self {
        Self { user_id, secret }
    }
}

#[async_trait]
impl Authenticator for LocalAuthenticator {
    async fn authenticate(&self, bearer_token: &str) -> Result<UserId, HarnessError> {
        let matches = self
            .secret
            .expose()
            .as_bytes()
            .ct_eq(bearer_token.as_bytes());
        if bool::from(matches) {
            Ok(self.user_id.clone())
        } else {
            Err(HarnessError::Unauthorized)
        }
    }
}
