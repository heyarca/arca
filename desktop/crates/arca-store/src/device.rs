use std::time::Duration;

use arca_core::transport::{HeaderValue, HttpRequest, Method, Url};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::time::Instant;

use crate::{
    DeviceAuthorization, DevicePoll, GitHubAccount, RelayError, RelayStore, Scoped,
    github::{GitHub, response_json},
    store::{Authorized, Scope},
};

pub(crate) struct DeviceFlow {
    code: String,
    interval: u32,
    expires_at: Instant,
    next_poll: Instant,
    polling: bool,
}

#[derive(Deserialize)]
struct CodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    interval: u32,
    expires_in: u32,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    interval: Option<u32>,
}

struct PollGuard<'a>(Scope<'a>);

impl Drop for PollGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.access(|state| {
            if let Some(flow) = &mut state.device {
                flow.polling = false;
            }
            Ok(())
        });
    }
}

impl RelayStore {
    pub async fn start_device_flow(
        &self,
        expected_generation: u32,
    ) -> Result<Scoped<DeviceAuthorization>, RelayError> {
        let github = &self.github;
        let client_id = github
            .client_id
            .as_deref()
            .ok_or(RelayError::NotConfigured)?;
        let scope = self.start_flow(expected_generation)?;
        let response: CodeResponse = github
            .form(scope, &github.device_code, &[("client_id", client_id)])
            .await?;
        if response.device_code.is_empty()
            || response.user_code.is_empty()
            || response.interval == 0
            || response.expires_in == 0
            || Url::parse(&response.verification_uri).ok().as_ref()
                != Some(&github.device_verification)
        {
            return Err(RelayError::InvalidResponse);
        }

        let now = Instant::now();
        scope.publish(|state| {
            state.device = Some(DeviceFlow {
                code: response.device_code,
                interval: response.interval,
                expires_at: now + seconds(response.expires_in),
                next_poll: now + seconds(response.interval),
                polling: false,
            });
            Ok(DeviceAuthorization {
                user_code: response.user_code,
                verification_url: github.device_verification.as_str().to_owned(),
                interval_seconds: response.interval,
                expires_in_seconds: response.expires_in,
            })
        })
    }

    pub fn cancel_device_flow(&self, expected_generation: u32) -> Result<u32, RelayError> {
        Ok(self.reset_flow(expected_generation)?.generation())
    }

    pub async fn poll_device_flow(
        &self,
        expected_generation: u32,
    ) -> Result<Scoped<DevicePoll>, RelayError> {
        let github = &self.github;
        let client_id = github
            .client_id
            .as_deref()
            .ok_or(RelayError::NotConfigured)?;
        let scope = self.expected_scope(expected_generation)?;
        let (code, interval, expires_at) = scope.access(|state| {
            let flow = state.device.as_mut().ok_or(RelayError::NoDeviceFlow)?;
            let now = Instant::now();
            if now >= flow.expires_at {
                state.device = None;
                return Err(RelayError::DeviceFlowExpired);
            }
            if flow.polling || now < flow.next_poll {
                let wait = if flow.polling {
                    flow.interval
                } else {
                    flow.next_poll.duration_since(now).as_secs_f64().ceil() as u32
                };
                return Ok((None, wait, flow.expires_at));
            }
            flow.polling = true;
            flow.next_poll = now + seconds(flow.interval);
            Ok((Some(flow.code.clone()), flow.interval, flow.expires_at))
        })?;
        let Some(code) = code else {
            return pending(scope, interval);
        };
        let _in_flight = PollGuard(scope);
        let response: TokenResponse = github
            .form(
                scope,
                &github.device_token,
                &[
                    ("client_id", client_id),
                    ("device_code", &code),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ],
            )
            .await?;
        scope.check()?;
        if Instant::now() >= expires_at {
            return finish_error(scope, RelayError::DeviceFlowExpired);
        }
        if let Some(token) = response.access_token.filter(|token| !token.is_empty()) {
            let account = github.user(scope, &token).await?;
            return scope.publish(|state| {
                if state
                    .device
                    .as_ref()
                    .is_none_or(|flow| Instant::now() >= flow.expires_at)
                {
                    state.device = None;
                    return Err(RelayError::DeviceFlowExpired);
                }
                state.device = None;
                let login = account.login.clone();
                state.authorized = Some(Authorized { account, token });
                Ok(DevicePoll::Authorized {
                    account: GitHubAccount { login },
                })
            });
        }
        match response.error.as_deref() {
            Some("authorization_pending") => pending(scope, interval),
            Some("slow_down") => {
                let minimum = interval.saturating_add(5);
                let wait = response.interval.unwrap_or(minimum).max(minimum);
                scope.publish(|state| {
                    let flow = state.device.as_mut().ok_or(RelayError::NoDeviceFlow)?;
                    flow.interval = wait;
                    flow.next_poll = Instant::now() + seconds(wait);
                    Ok(DevicePoll::Pending {
                        interval_seconds: wait,
                    })
                })
            }
            Some("access_denied") => finish_error(scope, RelayError::DeviceFlowDenied),
            Some("expired_token") => finish_error(scope, RelayError::DeviceFlowExpired),
            _ => Err(RelayError::InvalidResponse),
        }
    }
}

impl GitHub {
    async fn form<T: DeserializeOwned>(
        &self,
        scope: Scope<'_>,
        url: &Url,
        fields: &[(&str, &str)],
    ) -> Result<T, RelayError> {
        let mut request = HttpRequest::new(Method::POST, url.clone());
        request.response_body_limit = 64 * 1024;
        request
            .headers
            .insert("accept", HeaderValue::from_static("application/json"));
        request.headers.insert(
            "content-type",
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        request
            .headers
            .insert("user-agent", HeaderValue::from_static("Arca Desktop"));
        request.body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish()
            .into_bytes();
        let response = self.send(scope, request).await?;
        response_json(response)
    }
}

fn seconds(value: u32) -> Duration {
    Duration::from_secs(u64::from(value))
}

fn pending(scope: Scope<'_>, interval_seconds: u32) -> Result<Scoped<DevicePoll>, RelayError> {
    scope.scoped(DevicePoll::Pending { interval_seconds })
}

fn finish_error(scope: Scope<'_>, error: RelayError) -> Result<Scoped<DevicePoll>, RelayError> {
    scope.access(|state| {
        state.device = None;
        Err(error)
    })
}
