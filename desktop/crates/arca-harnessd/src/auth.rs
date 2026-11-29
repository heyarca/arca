//! Bearer authentication of callers on the loopback tcp endpoint (docs/architecture/v3):
//! the caller secret authorizes exactly the configured user, and the comparison runs in
//! constant time.

use arca_harness_api::{Authenticator, HarnessError, UserId};
use async_trait::async_trait;
use subtle::ConstantTimeEq;

use crate::secret::CallerSecret;

/// Authenticates a bearer token as the configured user. Every request on the tcp
/// endpoint carries the same secret, so the answer is a constant-time comparison, never
/// a user lookup.
#[derive(Debug)]
pub struct CallerAuthenticator {
    user_id: UserId,
    secret: CallerSecret,
}

impl CallerAuthenticator {
    pub fn new(user_id: UserId, secret: CallerSecret) -> Self {
        Self { user_id, secret }
    }
}

#[async_trait]
impl Authenticator for CallerAuthenticator {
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
