//! Approve-and-send for finished meeting notes. Port of the Swift app's
//! ComposioEmailSender + FinalPassRunner dedupe: every delivery is recorded in
//! the meeting's `share.json`, and nothing leaves without a POST from the
//! user's approval click.
use super::*;
use async_trait::async_trait;
use axum::extract::Extension;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub(super) mod connections;

const COMPOSIO: &str = "https://backend.composio.dev/api/v3";
/// Arca's server-side connector proxy: it picks the account from the device sign-in.
const ARCA_CLOUD: &str = "https://arca-the-zone-bio.vercel.app/api/arca/cloud/composio";
const MAX_RECIPIENTS: usize = 25;
const MAX_SUMMARY: usize = 200_000;
/// The meeting PDF the card attaches to the email. Gmail allows 25 MB; notes stay far below this.
const MAX_ATTACHMENT: usize = 10 * 1024 * 1024;
/// The approval body: the summary and the base64 PDF.
pub(super) const MAX_APPROVAL_BYTES: usize = MAX_ATTACHMENT * 4 / 3 + 1024 * 1024;
/// A send whose outcome is not known: cut off mid-flight, timed out, or a 5xx
/// after the request left. It may have been delivered, so it is never sent
/// again without the user's explicit "send again" confirmation.
const UNKNOWN: &str = "unknown";
/// What earlier builds recorded for the same case.
const LEGACY_UNKNOWN: &str = "interrupted";
/// Auto-fill attendees only when the one overlapping event ends within this of
/// the recording and starts within it (or before the recording, for a late start).
const TOLERANCE: i64 = 10 * 60_000;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(super) enum Rule {
    #[default]
    Attendees,
    Me,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Settings {
    #[serde(default = "yes")]
    auto_send: bool,
    #[serde(default)]
    recipients: Rule,
    #[serde(default)]
    slack_channel: Option<String>,
}
fn yes() -> bool {
    true
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_send: true,
            recipients: Rule::Attendees,
            slack_channel: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivery {
    to: String,
    /// sha256(meeting, target, content): the same send always has the same key.
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    started_at: Option<i64>,
    #[serde(default)]
    sent_at: Option<i64>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    receipt: Option<String>,
}
impl Delivery {
    fn delivered(&self) -> bool {
        self.sent_at.is_some()
    }
    fn unknown(&self) -> bool {
        matches!(self.error.as_deref(), Some(UNKNOWN | LEGACY_UNKNOWN))
    }
    fn in_flight(&self) -> bool {
        self.started_at.is_some() && self.sent_at.is_none() && self.error.is_none()
    }
    fn new(to: String) -> Self {
        Self {
            to,
            key: None,
            started_at: None,
            sent_at: None,
            error: None,
            receipt: None,
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shared {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sender: Option<String>,
    approved_at: Option<i64>,
    /// The relay `sharedAt` this Mac wrote; any other value came from another device.
    #[serde(default)]
    claimed_at: Option<String>,
    subject: String,
    summary: String,
    emails: Vec<Delivery>,
    slack: Option<Delivery>,
    /// The PDF that went with the emails: its name, size and hash, never its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachment: Option<AttachmentRecord>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentRecord {
    name: String,
    bytes: usize,
    sha256: String,
}

/// A failed tool call. `maybe_sent` is true when the request may have reached
/// Gmail or Slack anyway (timeout, dropped connection, 5xx). `message` is ours,
/// short and generic: upstream error text never reaches share.json or the UI.
#[derive(Debug)]
pub(super) struct ToolError {
    message: String,
    maybe_sent: bool,
    cause: Cause,
}
/// Why a call failed, for the one place that tells the person what to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Cause {
    #[default]
    Other,
    /// This Mac has no Arca sign-in.
    SignedOut,
    /// The request never got an answer: no network, or the server was down.
    Unreached,
    /// Expired, revoked or declined access, or an account that is no longer linked.
    Refused,
    /// The server has no such operation.
    Unsupported,
}
impl ToolError {
    fn not_sent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            maybe_sent: false,
            cause: Cause::Other,
        }
    }
    fn because(mut self, cause: Cause) -> Self {
        self.cause = cause;
        self
    }
}

/// How one app stands on this account, as the last read of the server has it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Standing {
    statuses: HashMap<String, String>,
    /// A link that works is there.
    pub active: bool,
    /// Further active accounts of the same app that Arca does not read.
    pub others: usize,
    /// Every active account of this app, the one Arca reads first.
    pub ids: Vec<String>,
    /// The worst status of a link that is not active: `FAILED`, `EXPIRED`, `INACTIVE`, `INITIATED`.
    pub stalled: Option<String>,
}

mod choices;
use choices::{CHANGED, Choices, Lease, MAC};

pub(super) fn profile(chat: &Service) -> &Arc<Share> {
    chat.share.get_or_init(|| {
        let share = Share::for_owner(&chat.owner, &chat.state);
        share.tools.bind(&chat.owner, &chat.state);
        Arc::new(share)
    })
}

/// The outside world: Composio tools and the local calendar. Tests swap it.
#[async_trait]
pub(super) trait Connections: Send + Sync {
    fn choices(&self) -> Option<&Choices> {
        None
    }
    fn revision(&self, app: &str) -> u64 {
        self.choices().map_or(0, |c| {
            c.choice(app)
                .map_or(u64::MAX, |a| a.map_or(0, |a| a.generation))
        })
    }
    fn stamp(&self) -> Result<[u64; 4]> {
        let Some(c) = self.choices() else {
            return Ok([0; 4]);
        };
        Ok(c.snapshot(["GMAIL", "SLACK", "GOOGLECALENDAR", MAC])
            .map_err(|_| Failure(CHANGED))?
            .map(|a| a.generation))
    }
    fn require(&self, stamp: [u64; 4]) -> Result<()> {
        if self.stamp()? != stamp {
            return Err(Failure(CHANGED));
        }
        Ok(())
    }
    fn sender(&self) -> Result<Option<String>> {
        let Some(c) = self.choices() else {
            return Ok(None);
        };
        let identity = c
            .snapshot(["GMAIL", "SLACK"])
            .map_err(|_| Failure(CHANGED))?;
        Ok(Some(format!(
            "{:x}",
            Sha256::digest(json!(identity).to_string())
        )))
    }
    async fn probe(
        &self,
        app: &str,
        slug: &str,
        _lease: &Lease,
    ) -> std::result::Result<Value, ToolError> {
        self.tool(app, slug, json!({})).await
    }
    async fn start(&self, app: &str, _client: &str) -> std::result::Result<String, ToolError> {
        self.connect(app).await
    }
    /// Called with the daemon's owner and profile before any other method.
    fn bind(&self, _owner: &str, _state: &FsPath) {}
    fn connected(&self, toolkit: &str) -> bool;
    async fn tool(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
    ) -> std::result::Result<Value, ToolError>;
    async fn tool_at(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
        _stamp: [u64; 4],
    ) -> std::result::Result<Value, ToolError> {
        self.tool(toolkit, slug, args).await
    }
    /// Uploads a file for one tool's file argument; the returned value goes in that argument.
    async fn upload(
        &self,
        _toolkit: &str,
        _slug: &str,
        _stamp: [u64; 4],
        _file: &Attachment,
    ) -> std::result::Result<Value, ToolError> {
        Err(ToolError::not_sent("attachments are not supported"))
    }
    async fn calendar(&self, start: i64, end: i64) -> Vec<arca_connectors::Item>;
    /// Reads which toolkits are connected when that lives on a server; a no-op for local files.
    async fn refresh(&self) {
        let _ = self.reload().await;
    }
    /// The same, saying why it could not: no sign-in, or the server did not answer.
    async fn reload(&self) -> std::result::Result<(), Cause> {
        Ok(())
    }
    /// Read-only Gmail import never uses the cached sharing account or local credentials.
    async fn gmail_links(&self) -> std::result::Result<Value, super::gmail::Issue> {
        Err(super::gmail::Issue::Disconnected)
    }
    async fn gmail_read(
        &self,
        _account: &str,
        _read: super::gmail::Read,
    ) -> std::result::Result<Value, super::gmail::Issue> {
        Err(super::gmail::Issue::Disconnected)
    }
    /// The page that connects `toolkit` for this account, when the server can do that. An Err
    /// means "not here": the UI sends the user to Settings.
    async fn connect(&self, _toolkit: &str) -> std::result::Result<String, ToolError> {
        Err(ToolError::not_sent("connecting is not available"))
    }
    /// The calendar for the window: what it holds, or why Arca cannot read one.
    async fn calendar_view(&self, start: i64, end: i64) -> connections::CalendarView {
        let events = self.calendar(start, end).await;
        if events.is_empty() && !self.connected("GOOGLECALENDAR") {
            return connections::CalendarView::NotConnected;
        }
        connections::CalendarView::Events(events)
    }
    /// What the last read of the server says about `toolkit`.
    fn standing(&self, toolkit: &str) -> Standing {
        Standing {
            active: self.connected(toolkit),
            ..Standing::default()
        }
    }
    fn stop(&self, app: &str) -> std::result::Result<String, ToolError> {
        let choices = self.choices().ok_or_else(|| ToolError::not_sent(CHANGED))?;
        let first = choices
            .selected(app, self.standing(app).ids.first().cloned())
            .ok_or_else(|| ToolError::not_sent(CHANGED))?;
        choices.disconnect(app)?;
        Ok(first)
    }
    async fn unlink(&self, _id: &str) -> bool {
        false
    }
    #[cfg(test)]
    async fn disconnect(&self, app: &str) -> std::result::Result<bool, ToolError> {
        let id = self.stop(app)?;
        Ok(self.unlink(&id).await)
    }
}

/// A file sent with the approval, already checked.
pub(super) struct Attachment {
    name: String,
    mimetype: &'static str,
    bytes: Vec<u8>,
}
impl Attachment {
    /// Only a PDF under the size limit, with a plain file name, is accepted.
    fn pdf(raw: &AttachmentInput) -> Result<Self> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let bytes = STANDARD
            .decode(raw.data.as_bytes())
            .map_err(|_| Failure("invalid attachment"))?;
        if bytes.is_empty() || bytes.len() > MAX_ATTACHMENT || !bytes.starts_with(b"%PDF-") {
            return Err(Failure("invalid attachment"));
        }
        let stem: String = raw
            .name
            .trim()
            .trim_end_matches(".pdf")
            .chars()
            .filter(|c| {
                !c.is_control()
                    && !matches!(c, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*')
            })
            .take(120)
            .collect();
        let stem = stem.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(Self {
            name: format!(
                "{}.pdf",
                if stem.is_empty() {
                    "Meeting notes"
                } else {
                    &stem
                }
            ),
            mimetype: "application/pdf",
            bytes,
        })
    }
    fn record(&self) -> AttachmentRecord {
        AttachmentRecord {
            name: self.name.clone(),
            bytes: self.bytes.len(),
            sha256: format!("{:x}", Sha256::digest(&self.bytes)),
        }
    }
}

pub(in crate::desktop_chat) struct Share {
    tools: Arc<dyn Connections>,
    pub(super) lock: Mutex<()>,
}
impl Share {
    pub(super) fn new(tools: Arc<dyn Connections>) -> Self {
        Self {
            tools,
            lock: Mutex::new(()),
        }
    }
    pub(super) fn composio() -> Self {
        Self::new(Arc::new(Composio {
            path: Default::default(),
            base: COMPOSIO.into(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .build()
                .unwrap_or_default(),
            choices: Default::default(),
        }))
    }
    /// A signed-in account sends through Arca's server; the signed-out Mac user, through the
    /// Composio links the Swift app keeps in ~/.arca/connections.json.
    pub(super) fn for_owner(owner: &str, state: &FsPath) -> Self {
        if owner == "local" {
            return Self::composio();
        }
        Self::new(Arc::new(
            Cloud::new(
                ARCA_CLOUD,
                owner,
                state
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default(),
                Box::new(arca_relay_link::device_credential),
            )
            .remembering(state),
        ))
    }
    /// The tools, bound to this daemon's owner and profile.
    fn tools(&self, s: &Meetings) -> &dyn Connections {
        self.tools.bind(&s.chat.owner, &s.chat.state);
        &*self.tools
    }
    pub(super) fn gmail_tools(&self) -> &dyn Connections {
        &*self.tools
    }
    /// The tools with what is connected read again (rate-limited by the tools themselves).
    async fn fresh(&self, s: &Meetings) -> &dyn Connections {
        let tools = self.tools(s);
        tools.refresh().await;
        tools
    }
    pub(super) fn mac_enabled(&self, s: &Meetings) -> bool {
        self.tools(s)
            .choices()
            .is_none_or(|c| c.lease(MAC, MAC, None).is_ok())
    }
    pub(super) fn has_google_calendar(&self, s: &Meetings) -> bool {
        self.tools(s).connected("GOOGLECALENDAR")
    }
    /// Calendar events running at `start` or beginning shortly after it.
    pub(super) async fn events_at(&self, s: &Meetings, start: i64) -> Vec<arca_connectors::Item> {
        self.fresh(s)
            .await
            .calendar(start, start + super::live_event::NEAR)
            .await
    }
    /// The Gmail account's own address for the current lease.
    pub(super) async fn owner(&self, s: &Meetings) -> Option<String> {
        let tools = self.tools(s);
        let stamp = tools.stamp().ok()?;
        tools.refresh().await;
        tools.require(stamp).ok()?;
        if !tools.connected("GMAIL") {
            return None;
        }
        let data = tools
            .tool_at("GMAIL", "GMAIL_GET_PROFILE", json!({}), stamp)
            .await
            .ok()?;
        tools.require(stamp).ok()?;
        connections::proof("GMAIL", &data).ok()?
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    composio_api_key: Option<String>,
    user_id: Option<String>,
    #[serde(default)]
    connected_accounts: HashMap<String, String>,
}
struct Composio {
    /// Set once from the daemon owner; unset or None reads as "not connected".
    path: std::sync::OnceLock<Option<PathBuf>>,
    base: String,
    http: reqwest::Client,
    choices: Choices,
}
/// Where the signed-out Mac user's Composio links live: the Swift app keeps them in
/// ~/.arca/connections.json. A signed-in owner never reads any file on this Mac: its Gmail and
/// Slack are connected server-side (`Cloud`), so one account can never send through another's.
fn connections_path(owner: &str, home: Option<PathBuf>) -> Option<PathBuf> {
    (owner == "local")
        .then_some(home)
        .flatten()
        .filter(|h| h.is_absolute())
        .map(|h| h.join(".arca/connections.json"))
}

impl Composio {
    /// Read on every call so connecting a toolkit later needs no restart.
    fn config(&self) -> Option<Config> {
        let path = self.path.get()?.as_ref()?;
        let mut config: Config = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        config
            .connected_accounts
            .retain(|app, id| self.choices.selected(app, Some(id.clone())).as_ref() == Some(id));
        Some(config)
    }
}
#[async_trait]
impl Connections for Composio {
    fn choices(&self) -> Option<&Choices> {
        Some(&self.choices)
    }
    fn bind(&self, owner: &str, state: &FsPath) {
        self.path
            .get_or_init(|| connections_path(owner, std::env::home_dir()));
        self.choices.at(state);
    }
    fn standing(&self, toolkit: &str) -> Standing {
        let id = self
            .config()
            .and_then(|c| c.connected_accounts.get(toolkit).cloned())
            .filter(|id| !id.is_empty());
        Standing {
            active: self.connected(toolkit),
            ids: id.into_iter().collect(),
            ..Standing::default()
        }
    }
    fn connected(&self, toolkit: &str) -> bool {
        self.config().is_some_and(|c| {
            c.composio_api_key.is_some_and(|k| !k.is_empty())
                && c.connected_accounts
                    .get(toolkit)
                    .is_some_and(|a| !a.is_empty())
        })
    }
    async fn tool(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
    ) -> std::result::Result<Value, ToolError> {
        self.tool_at(
            toolkit,
            slug,
            args,
            self.stamp().map_err(|_| ToolError::not_sent(CHANGED))?,
        )
        .await
    }
    async fn tool_at(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
        stamp: [u64; 4],
    ) -> std::result::Result<Value, ToolError> {
        let config = self
            .config()
            .ok_or_else(|| ToolError::not_sent("Composio is not set up"))?;
        let key = config
            .composio_api_key
            .filter(|k| !k.is_empty())
            .ok_or_else(|| ToolError::not_sent("Composio is not set up"))?;
        let account = config
            .connected_accounts
            .get(toolkit)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| ToolError::not_sent(format!("{toolkit} is not connected")))?;
        let lease = self.choices.lease(toolkit, account, None)?;
        self.require(stamp)
            .map_err(|_| ToolError::not_sent(CHANGED))?;
        let response = self
            .http
            .post(format!("{}/tools/execute/{slug}", self.base))
            .header("x-api-key", key)
            .json(&json!({"user_id":config.user_id.unwrap_or_default(),"connected_account_id":account,"arguments":args}))
            .send()
            .await
            .map_err(unreached)?;
        let data = tool_result(response, toolkit).await?;
        self.choices.check(&lease)?;
        if matches!(slug, "GMAIL_GET_PROFILE" | "GOOGLECALENDAR_EVENTS_LIST")
            && (connections::proof(toolkit, &data).is_ok() || data["items"].is_array())
        {
            self.choices.commit(&lease)?;
        }
        Ok(data)
    }
    /// Composio's presigned upload (the flow the Swift app verified): ask for an upload URL with
    /// the file's md5, PUT the bytes there, then pass `{name, mimetype, s3key}` to the tool.
    async fn upload(
        &self,
        toolkit: &str,
        slug: &str,
        stamp: [u64; 4],
        file: &Attachment,
    ) -> std::result::Result<Value, ToolError> {
        let config = self
            .config()
            .ok_or_else(|| ToolError::not_sent("Composio is not set up"))?;
        let key = config
            .composio_api_key
            .filter(|k| !k.is_empty())
            .ok_or_else(|| ToolError::not_sent("Composio is not set up"))?;
        let account = config
            .connected_accounts
            .get(toolkit)
            .ok_or_else(|| ToolError::not_sent(CHANGED))?;
        let lease = self.choices.lease(toolkit, account, None)?;
        self.require(stamp)
            .map_err(|_| ToolError::not_sent(CHANGED))?;
        let md5 = md5_hex(&file.bytes);
        let request = json!({"toolkit_slug":toolkit.to_lowercase(),"tool_slug":slug,"filename":file.name,"mimetype":file.mimetype,"md5":md5});
        let response = self
            .http
            .post(format!("{}/files/upload/request", self.base))
            .header("x-api-key", key)
            .json(&request)
            .send()
            .await
            .map_err(|_| ToolError::not_sent("could not upload the attachment"))?;
        put_presigned(&self.http, response, file, &self.choices, &lease).await
    }
    /// The Mac's calendar first. When it gives nothing (no Calendar permission, or the Google
    /// account isn't added to macOS Calendar), the connected Google Calendar over Composio.
    async fn calendar(&self, start: i64, end: i64) -> Vec<arca_connectors::Item> {
        calendar_via(self, start, end).await
    }
    async fn calendar_view(&self, start: i64, end: i64) -> connections::CalendarView {
        connections::calendar_readable(self, start, end).await
    }
}

fn unreached(e: reqwest::Error) -> ToolError {
    ToolError {
        // Only a refused connection proves the request never left.
        maybe_sent: !e.is_connect(),
        message: "could not reach Composio".into(),
        cause: Cause::Unreached,
    }
}
/// A tool call's answer, the same from Composio directly and through Arca's server.
async fn tool_result(
    response: reqwest::Response,
    toolkit: &str,
) -> std::result::Result<Value, ToolError> {
    let status = response.status();
    if !status.is_success() {
        return Err(ToolError {
            maybe_sent: status.is_server_error(),
            message: format!("Composio refused the request (HTTP {})", status.as_u16()),
            cause: if matches!(status.as_u16(), 401 | 403 | 404) {
                Cause::Refused
            } else {
                Cause::Other
            },
        });
    }
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if body["successful"] != true || !body["data"].is_object() {
        return Err(ToolError::not_sent(format!(
            "{toolkit} refused the message (HTTP {})",
            status.as_u16()
        ))
        .because(Cause::Refused));
    }
    let mut data = body["data"].clone();
    if let (Some(fields), Some(log)) = (data.as_object_mut(), body["log_id"].as_str()) {
        fields.insert("log_id".into(), log.into());
    }
    Ok(data)
}
fn md5_hex(bytes: &[u8]) -> String {
    use md5::{Digest as _, Md5};
    Md5::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
/// Second half of Composio's presigned upload: PUT the bytes where `response` says, then give the
/// tool `{name, mimetype, s3key}`. `http` carries no account credential: the URL is S3's.
async fn put_presigned(
    http: &reqwest::Client,
    response: reqwest::Response,
    file: &Attachment,
    choices: &Choices,
    lease: &Lease,
) -> std::result::Result<Value, ToolError> {
    let failed = || ToolError::not_sent("could not upload the attachment");
    if !response.status().is_success() {
        return Err(failed());
    }
    let body: Value = response.json().await.map_err(|_| failed())?;
    let (Some(s3key), Some(url)) = (
        body["key"].as_str(),
        body["new_presigned_url"]
            .as_str()
            .or(body["newPresignedUrl"].as_str()),
    ) else {
        return Err(failed());
    };
    choices.check(lease)?;
    let put = http
        .put(url)
        .header("content-type", file.mimetype)
        .body(file.bytes.clone())
        .send()
        .await
        .map_err(|_| failed())?;
    choices.check(lease)?;
    if !put.status().is_success() {
        return Err(failed());
    }
    Ok(json!({"name":file.name,"mimetype":file.mimetype,"s3key":s3key}))
}
async fn calendar_via(c: &dyn Connections, start: i64, end: i64) -> Vec<arca_connectors::Item> {
    match c.calendar_view(start, end).await {
        connections::CalendarView::Events(items) | connections::CalendarView::Partial(items) => {
            items
                .into_iter()
                .filter(|e| e.reference["allDay"] != true)
                .collect()
        }
        _ => vec![],
    }
}
/// The connected Google Calendar's events in the window; None when it could not be read.
async fn google_calendar(
    c: &dyn Connections,
    stamp: [u64; 4],
    start: i64,
    end: i64,
) -> Option<Vec<arca_connectors::Item>> {
    let rfc = |ms: i64| {
        time::OffsetDateTime::from_unix_timestamp(ms / 1000)
            .ok()
            .and_then(|t| {
                t.format(&time::format_description::well_known::Rfc3339)
                    .ok()
            })
    };
    // The Google API ignores milliseconds. Round the upper bound outwards.
    let (from, to) = (rfc(start)?, rfc(end.saturating_add(999))?);
    let args = json!({"calendarId":"primary","timeMin":from,"timeMax":to,"singleEvents":true,"maxResults":250});
    let data = c
        .tool_at("GOOGLECALENDAR", "GOOGLECALENDAR_EVENTS_LIST", args, stamp)
        .await
        .ok()?;
    data["items"]
        .as_array()
        .or_else(|| data["response_data"]["items"].as_array())?;
    Some(google_events(&data))
}

/// Gmail and Slack for a signed-in account, connected on Arca's server: the server decides which
/// account from the device sign-in, so nothing on this Mac (no Composio key, no connections file)
/// is read or copied, and no other account's links are reachable.
struct Cloud {
    base: String,
    /// The account this daemon was started for; the server refuses calls once the device is
    /// linked to a different account.
    owner: String,
    // SHA-256 of [organizationId,userId], as derived by Electron in bundledChat.ts.
    profile: String,
    /// The device sign-in the shell keeps fresh in the daemon; None while signed out.
    token: Box<dyn Fn() -> Option<String> + Send + Sync>,
    http: reqwest::Client,
    /// How each app stands, from the same read.
    standing: std::sync::Mutex<HashMap<String, Standing>>,
    choices: Choices,
}
impl Cloud {
    async fn execute(
        &self,
        lease: &Lease,
        slug: &str,
        args: Value,
    ) -> std::result::Result<Value, ToolError> {
        let request = self.authorized(
            self.http
                .post(format!("{}/tools/execute/{slug}", self.base))
                .json(&json!({"connected_account_id":lease.choice.id,"arguments":args})),
        )?;
        self.choices.check(lease)?;
        let response = request.send().await.map_err(unreached)?;
        let data = tool_result(response, &lease.app).await?;
        if self.choices.check(lease).is_err() {
            return Err(ToolError {
                message: CHANGED.into(),
                maybe_sent: true,
                cause: Cause::Other,
            });
        }
        Ok(data)
    }
    fn lease(&self, app: &str) -> std::result::Result<Lease, ToolError> {
        let id = self
            .standing(app)
            .ids
            .into_iter()
            .next()
            .ok_or_else(|| ToolError::not_sent(CHANGED))?;
        self.choices.lease(app, &id, None)
    }

    fn new(
        base: &str,
        owner: &str,
        profile: &str,
        token: Box<dyn Fn() -> Option<String> + Send + Sync>,
    ) -> Self {
        Self {
            base: base.into(),
            owner: owner.into(),
            profile: profile.into(),
            token,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                // The device credential never follows a redirect.
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap_or_default(),
            standing: Default::default(),
            choices: Default::default(),
        }
    }
    /// Remembers chosen accounts in this profile's folder.
    fn remembering(self, state: &FsPath) -> Self {
        self.choices.at(state);
        self
    }
    fn authorized(
        &self,
        request: reqwest::RequestBuilder,
    ) -> std::result::Result<reqwest::RequestBuilder, ToolError> {
        let token = (self.token)().ok_or_else(|| {
            ToolError::not_sent("sign in to Arca first").because(Cause::SignedOut)
        })?;
        Ok(request
            .header("x-arca-device", token)
            .header("x-arca-expected-owner", &self.owner))
    }
    async fn gmail_json(
        &self,
        request: reqwest::RequestBuilder,
    ) -> std::result::Result<Value, super::gmail::Issue> {
        use super::gmail::Issue;
        if self.profile.len() != 64 || !self.profile.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Issue::ScopeChanged);
        }
        let mut response = self
            .authorized(request)
            .map_err(|_| Issue::Disconnected)?
            .header("x-arca-expected-profile", &self.profile)
            .send()
            .await
            .map_err(|_| Issue::Unavailable)?;
        match response.status().as_u16() {
            200 => {}
            401 | 404 => return Err(Issue::Disconnected),
            403 => return Err(Issue::ReadDenied),
            _ => return Err(Issue::Unavailable),
        }
        // Older proxies cannot verify the organization. Do not consume their payloads.
        if response
            .headers()
            .get("x-arca-profile")
            .and_then(|h| h.to_str().ok())
            != Some(self.profile.as_str())
        {
            return Err(Issue::ScopeChanged);
        }
        // Bound untrusted provider responses before parsing. Never log the response.
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Issue::Unavailable)? {
            if body.len() + chunk.len() > 256 * 1024 {
                return Err(Issue::Unavailable);
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| Issue::Unavailable)
    }
    async fn json(
        &self,
        request: reqwest::RequestBuilder,
    ) -> std::result::Result<Value, ToolError> {
        let failed = || ToolError::not_sent("could not reach Arca");
        let response = self
            .authorized(request)?
            .send()
            .await
            .map_err(|_| failed().because(Cause::Unreached))?;
        if !response.status().is_success() {
            let refused = matches!(response.status().as_u16(), 401 | 403);
            return Err(failed().because(if refused {
                Cause::Refused
            } else {
                Cause::Other
            }));
        }
        response.json().await.map_err(|_| failed())
    }
}
#[async_trait]
impl Connections for Cloud {
    fn choices(&self) -> Option<&Choices> {
        Some(&self.choices)
    }
    fn connected(&self, toolkit: &str) -> bool {
        self.standing(toolkit).active
    }
    async fn probe(
        &self,
        _app: &str,
        slug: &str,
        lease: &Lease,
    ) -> std::result::Result<Value, ToolError> {
        self.execute(lease, slug, json!({})).await
    }
    async fn gmail_links(&self) -> std::result::Result<Value, super::gmail::Issue> {
        use super::gmail::Issue;
        let generation = self.revision("GMAIL");
        if self
            .choices
            .choice("GMAIL")
            .map_err(|_| Issue::Unavailable)?
            .is_some_and(|c| c.id.is_none())
        {
            return Err(Issue::Disconnected);
        }
        let mut list = self
            .gmail_json(self.http.get(format!("{}/connected_accounts", self.base)))
            .await?;
        if generation != self.revision("GMAIL") {
            return Err(Issue::ScopeChanged);
        }
        let rows = list["items"].as_array_mut().ok_or(Issue::Unavailable)?;
        let first = rows
            .iter()
            .find(|r| r["toolkit"]["slug"] == "gmail" && r["status"] == "ACTIVE")
            .and_then(|r| r["id"].as_str())
            .map(str::to_owned);
        let chosen = self.choices.selected("GMAIL", first);
        rows.retain(|r| {
            r["toolkit"]["slug"] != "gmail" || chosen.as_deref().is_some_and(|id| r["id"] == id)
        });
        Ok(list)
    }
    async fn gmail_read(
        &self,
        account: &str,
        read: super::gmail::Read,
    ) -> std::result::Result<Value, super::gmail::Issue> {
        let lease = self
            .choices
            .lease("GMAIL", account, None)
            .map_err(|_| super::gmail::Issue::Disconnected)?;
        let (slug, arguments) = read.request();
        let data = self
            .gmail_json(
                self.http
                    .post(format!("{}/tools/execute/{slug}", self.base))
                    .json(&json!({"connected_account_id":account,"arguments":arguments})),
            )
            .await?;
        if data["successful"] != true || !data["data"].is_object() {
            return Err(super::gmail::Issue::ReadDenied);
        }
        self.choices
            .check(&lease)
            .map_err(|_| super::gmail::Issue::ScopeChanged)?;
        if slug == "GMAIL_GET_PROFILE" && connections::proof("GMAIL", &data["data"]).is_ok() {
            self.choices
                .commit(&lease)
                .map_err(|_| super::gmail::Issue::ScopeChanged)?;
        }
        Ok(data["data"].clone())
    }
    async fn reload(&self) -> std::result::Result<(), Cause> {
        if (self.token)().is_none() {
            if let Ok(mut s) = self.standing.lock() {
                s.clear();
            }
            return Err(Cause::SignedOut);
        };
        let list = match self
            .json(self.http.get(format!("{}/connected_accounts", self.base)))
            .await
        {
            Ok(list) => list,
            Err(e) => return Err(e.cause),
        };
        let mut standing: HashMap<String, Standing> = HashMap::new();
        for row in list["items"].as_array().ok_or(Cause::Other)? {
            let (Some(app), Some(id), Some(status)) = (
                row["toolkit"]["slug"].as_str(),
                row["id"].as_str().filter(|id| !id.is_empty()),
                row["status"].as_str(),
            ) else {
                continue;
            };
            let entry = standing.entry(app.to_ascii_uppercase()).or_default();
            let status = status.to_ascii_uppercase();
            entry.statuses.insert(id.into(), status.clone());
            if status == "ACTIVE" {
                entry.ids.push(id.into());
            } else if entry
                .stalled
                .as_deref()
                .is_none_or(|old| stall(old) < stall(&status))
            {
                entry.stalled = Some(status);
            }
        }
        *self.standing.lock().map_err(|_| Cause::Other)? = standing;
        Ok(())
    }
    fn standing(&self, toolkit: &str) -> Standing {
        let mut known = self
            .standing
            .lock()
            .ok()
            .and_then(|s| s.get(toolkit).cloned())
            .unwrap_or_default();
        let chosen = self.choices.selected(toolkit, known.ids.first().cloned());
        known.others = known.ids.len().saturating_sub(1);
        known.ids.retain(|id| Some(id) == chosen.as_ref());
        known.active = !known.ids.is_empty();
        if let Ok(Some(choice)) = self.choices.choice(toolkit) {
            known.stalled = choice.id.map(|id| {
                known
                    .statuses
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "EXPIRED".into())
            });
        }
        known
    }
    async fn unlink(&self, first: &str) -> bool {
        if !first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return false;
        }
        match self
            .authorized(
                self.http
                    .delete(format!("{}/connected_accounts/{first}", self.base)),
            )
            .map(|request| request.send())
        {
            Ok(sent) => sent
                .await
                .is_ok_and(|response| response.status().is_success()),
            Err(_) => false,
        }
    }
    async fn tool(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
    ) -> std::result::Result<Value, ToolError> {
        self.tool_at(
            toolkit,
            slug,
            args,
            self.stamp().map_err(|_| ToolError::not_sent(CHANGED))?,
        )
        .await
    }
    async fn tool_at(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
        stamp: [u64; 4],
    ) -> std::result::Result<Value, ToolError> {
        let lease = self.lease(toolkit)?;
        self.require(stamp)
            .map_err(|_| ToolError::not_sent(CHANGED))?;
        let data = self.execute(&lease, slug, args).await?;
        if matches!(slug, "GMAIL_GET_PROFILE" | "GOOGLECALENDAR_EVENTS_LIST")
            && connections::proof(toolkit, &data).is_ok()
        {
            self.choices.commit(&lease)?;
        }
        Ok(data)
    }
    async fn upload(
        &self,
        toolkit: &str,
        slug: &str,
        stamp: [u64; 4],
        file: &Attachment,
    ) -> std::result::Result<Value, ToolError> {
        let lease = self.lease(toolkit)?;
        self.require(stamp)
            .map_err(|_| ToolError::not_sent(CHANGED))?;
        let request = json!({"toolkit_slug":toolkit.to_lowercase(),"tool_slug":slug,"filename":file.name,"mimetype":file.mimetype,"md5":md5_hex(&file.bytes)});
        let response = self
            .authorized(
                self.http
                    .post(format!("{}/files/upload/request", self.base))
                    .json(&request),
            )?
            .send()
            .await
            .map_err(|_| ToolError::not_sent("could not upload the attachment"))?;
        // S3, not Arca: a plain client, so the device credential stays with Arca's server.
        put_presigned(
            &reqwest::Client::new(),
            response,
            file,
            &self.choices,
            &lease,
        )
        .await
    }
    async fn calendar(&self, start: i64, end: i64) -> Vec<arca_connectors::Item> {
        calendar_via(self, start, end).await
    }
    async fn calendar_view(&self, start: i64, end: i64) -> connections::CalendarView {
        connections::calendar_readable(self, start, end).await
    }
    async fn connect(&self, toolkit: &str) -> std::result::Result<String, ToolError> {
        self.start(toolkit, &Uuid::new_v4().to_string()).await
    }
    async fn start(&self, toolkit: &str, client: &str) -> std::result::Result<String, ToolError> {
        self.choices
            .begin(toolkit, client, self.standing(toolkit).ids.first().cloned())?;
        let failed = |m: &str| ToolError::not_sent(m.to_owned());
        let slug = toolkit.to_ascii_lowercase();
        let configs = self
            .json(
                self.http
                    .get(format!("{}/auth_configs?toolkit_slug={slug}", self.base)),
            )
            .await?;
        let auth = configs["items"][0]["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                failed("this app is not set up for connecting").because(Cause::Unsupported)
            })?;
        self.choices.starting(toolkit, client)?;
        let link = self
            .json(
                self.http
                    .post(format!("{}/connected_accounts/link", self.base))
                    .json(&json!({"auth_config_id": auth})),
            )
            .await?;
        let url = link["redirect_url"]
            .as_str()
            .filter(|u| sign_in_url(u))
            .ok_or_else(|| failed("invalid sign-in link"))?;
        let id = link["connected_account_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| failed("missing connected account"))?;
        self.choices.linked(toolkit, client, id)?;
        Ok(url.into())
    }
}
fn sign_in_url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str() == Some("connect.composio.dev")
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && u.path().starts_with("/link/")
    })
}

/// How much a link that is not active says about what went wrong; the worst one is kept.
fn stall(status: &str) -> u8 {
    match status {
        "FAILED" => 3,
        "EXPIRED" => 2,
        "INACTIVE" => 1,
        _ => 0,
    }
}

/// Google Calendar `events.list` items in the shape the Mac calendar reader returns:
/// timed and all-day events, attendees other than the calendar's owner, declined events skipped.
fn google_events(data: &Value) -> Vec<arca_connectors::Item> {
    let ms = |v: &Value| {
        if let Some(date) = v["date"].as_str() {
            return Some(
                date.parse::<jiff::civil::Date>()
                    .ok()?
                    .at(0, 0, 0, 0)
                    .to_zoned(jiff::tz::TimeZone::system())
                    .ok()?
                    .timestamp()
                    .as_millisecond(),
            );
        }
        time::OffsetDateTime::parse(
            v["dateTime"].as_str()?,
            &time::format_description::well_known::Rfc3339,
        )
        .ok()
        .map(|t| (t.unix_timestamp_nanos() / 1_000_000) as i64)
    };
    let items = data
        .get("items")
        .or_else(|| data["response_data"].get("items"))
        .and_then(Value::as_array);
    items
        .into_iter()
        .flatten()
        .filter(|e| e["status"].as_str() != Some("cancelled"))
        .filter(|e| {
            !e["attendees"].as_array().is_some_and(|a| {
                a.iter()
                    .any(|p| p["self"] == true && p["responseStatus"].as_str() == Some("declined"))
            })
        })
        .filter_map(|e| {
            let (start, end) = (ms(&e["start"])?, ms(&e["end"])?);
            let participants = e["attendees"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| {
                    p["self"] != true && p["resource"] != true && p["responseStatus"] != "declined"
                })
                .map(|p| {
                    let email = p["email"].as_str().unwrap_or_default();
                    json!({"name": p["displayName"].as_str().unwrap_or(email), "email": email})
                })
                .collect();
            let recorder = e["attendees"]
                .as_array()
                .and_then(|a| a.iter().find(|p| p["self"] == true))
                .map(|p| json!({"name":p["displayName"],"email":p["email"]}));
            Some(arca_connectors::Item {
                account: "google".into(),
                id: e["id"].as_str().unwrap_or_default().into(),
                at: start,
                body: e["summary"].as_str().unwrap_or_default().into(),
                participants,
                candidates: vec![],
                reference: json!({"endAt": end,"recorder":recorder,"allDay":e["start"]["date"].is_string()}),
            })
        })
        .collect()
}

pub(super) fn valid_email(raw: &str) -> bool {
    let Some((local, domain)) = raw.split_once('@') else {
        return false;
    };
    raw.len() <= 254
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && raw
            .chars()
            .all(|c| c.is_ascii_graphic() && !"<>,;:\"()[]\\".contains(c))
}
fn valid_channel(raw: &str) -> bool {
    (1..=32).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_alphanumeric())
}
/// Trimmed, case-insensitively unique, original order (Swift normalizedRecipients).
fn normalized(recipients: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    recipients
        .into_iter()
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty() && seen.insert(r.to_lowercase()))
        .collect()
}

/// Exactly one overlapping event with a close end and a plausible start can
/// be matched. Otherwise the largest overlap is only a suggestion.
fn matching_events(
    items: &[arca_connectors::Item],
    start: i64,
    end: i64,
) -> (
    Option<&arca_connectors::Item>,
    Option<&arca_connectors::Item>,
) {
    let overlapping: Vec<_> = items
        .iter()
        .filter_map(|item| {
            let until = item.reference["endAt"].as_i64()?;
            let overlap = until.min(end) - item.at.max(start);
            // Twelve hours or more is an all-day block, not this meeting.
            (overlap > 0 && until - item.at < 12 * 3_600_000).then_some((overlap, until, item))
        })
        .collect();
    // The one overlapping event, matched at both ends, or a guest who ran late: the recording
    // starts inside the slot and stops when the slot does.
    if let [(_, until, only)] = overlapping.as_slice()
        && (end - until).abs() <= TOLERANCE
        && ((only.at - start).abs() <= TOLERANCE || start >= only.at)
    {
        return (Some(only), None);
    }
    let suggestion = overlapping
        .iter()
        .max_by_key(|(overlap, _, _)| *overlap)
        .map(|(_, _, item)| *item);
    (None, suggestion)
}

/// `preselect` is false for a signed-in account: the calendar read here is the Mac's, not
/// necessarily that account's, so even a matching event is only a suggestion the user must tick.
fn attendees(
    items: &[arca_connectors::Item],
    start: i64,
    end: i64,
    preselect: bool,
) -> (Vec<String>, Option<(String, Vec<String>)>) {
    let emails = |item: &arca_connectors::Item| -> Vec<String> {
        normalized(
            item.participants
                .iter()
                .filter_map(|p| p["email"].as_str())
                .filter(|e| valid_email(e))
                .map(str::to_owned),
        )
    };
    let (matched, suggestion) = matching_events(items, start, end);
    let (matched, suggestion) = if preselect {
        (matched, suggestion)
    } else {
        (None, matched.or(suggestion))
    };
    (
        matched.map(emails).unwrap_or_default(),
        suggestion
            .map(|item| (item.body.chars().take(200).collect(), emails(item)))
            .filter(|(_, list)| !list.is_empty()),
    )
}

/// The calendar event this recording belongs to, for the notes prompt: its title and who was
/// invited, so the notes can name people instead of "an advisor". The event the share card would
/// pre-select, or else the one the recording screen showed, so a meeting that ends early keeps the
/// names it was recorded under. An event that began only after the recording ended lends nothing.
/// Recipients are never chosen here.
pub(super) async fn invited(s: &Meetings, m: &Meeting) -> Option<Value> {
    let window = m.recording_window?;
    let (start, end) = (window.started_at_ms, window.ended_at_ms);
    let until = end.max(start + super::live_event::NEAR);
    let items = s.share.fresh(s).await.calendar(start, until).await;
    let (matched, _) = matching_events(&items, start, end);
    let shown = || super::live_event::pick(&items, start).filter(|event| event.at < end);
    let event = matched.or_else(shown)?;
    let invited = super::live_event::with_known_names(s, &event.participants);
    Some(
        json!({"title": event.body, "invited": invited, "recorder":event.reference.get("recorder")}),
    )
}

/// Same meeting, same target, same text: same key.
fn idempotency_key(id: Uuid, kind: &str, to: &str, subject: &str, summary: &str) -> String {
    let content = Sha256::digest(format!("{subject}\n{summary}").as_bytes());
    let key = Sha256::digest(format!("{id}\n{kind}:{}\n{content:x}", to.to_lowercase()).as_bytes());
    format!("{key:x}")[..32].to_owned()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
/// The summary is markdown the user may have edited: headings, bullets and
/// bold lines become HTML; everything else is escaped text.
fn html(subject: &str, summary: &str, created_at: i64) -> String {
    let korean = summary
        .chars()
        .chain(subject.chars())
        .any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c));
    let when = jiff::Timestamp::from_millisecond(created_at)
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let mut out = format!(
        r#"<div style="font-family:-apple-system,sans-serif;max-width:640px"><h2 style="margin-bottom:2px">{}</h2><p style="color:#777;margin-top:0">{} · Arca</p>"#,
        escape(subject),
        when
    );
    for line in summary.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let heading = line.trim_start_matches('#');
        if heading.len() < line.len() && heading.starts_with(' ') {
            out += &format!("<h3>{}</h3>", escape(heading.trim()));
        } else if let Some(item) = line.strip_prefix("- ").or(line.strip_prefix("• ")) {
            out += &format!(r#"<p style="margin:2px 0 2px 12px">• {}</p>"#, escape(item));
        } else if line.len() > 4
            && line.starts_with("**")
            && line.ends_with("**")
            && !line[2..line.len() - 2].contains("**")
        {
            out += &format!(
                r#"<p style="margin:10px 0 2px"><strong>{}</strong></p>"#,
                escape(&line[2..line.len() - 2])
            );
        } else {
            out += &format!(r#"<p style="margin:4px 0">{}</p>"#, escape(line));
        }
    }
    out += &format!(
        r#"<p style="color:#aaa;font-size:12px">{}</p></div>"#,
        if korean {
            "승인한 회의록을 Arca가 보냈어요."
        } else {
            "Sent by Arca after you approved these notes."
        }
    );
    out
}
fn receipt(data: &Value) -> Option<String> {
    let inner = data.get("response_data").unwrap_or(data);
    [
        &inner["id"],
        &inner["ts"],
        &inner["message"]["ts"],
        &data["log_id"],
    ]
    .into_iter()
    .find_map(|v| v.as_str().map(str::to_owned))
}

fn settings_path(s: &Meetings) -> PathBuf {
    s.dir.join("share-settings.json")
}
fn load_settings(s: &Meetings) -> Result<Settings> {
    let path = settings_path(s);
    if path.try_exists()? {
        read(&path)
    } else {
        Ok(Settings::default())
    }
}
fn load(s: &Meetings, id: Uuid) -> Result<Option<Shared>> {
    let path = s.folder(id).join("share.json");
    if path.try_exists()? {
        Ok(Some(read(&path)?))
    } else {
        Ok(None)
    }
}

/// Where this account may post: its own DM and the channels it is a confirmed member of.
struct SlackTargets {
    me: Option<String>,
    channels: Vec<(String, String)>,
}
impl SlackTargets {
    fn allows(&self, target: &str) -> bool {
        self.me.as_deref() == Some(target) || self.channels.iter().any(|(id, _)| id == target)
    }
}
/// Read fresh from Slack. Err when Slack is unreachable: callers fail closed.
async fn slack_targets(s: &Meetings) -> std::result::Result<SlackTargets, ()> {
    let tools = s.share.tools(s);
    let stamp = tools.stamp().map_err(|_| ())?;
    tools.refresh().await;
    tools.require(stamp).map_err(|_| ())?;
    if !tools.connected("SLACK") {
        return Err(());
    }
    let owner = s.share.owner(s).await;
    tools.require(stamp).map_err(|_| ())?;
    let me = match owner {
        Some(email) => tools
            .tool_at(
                "SLACK",
                "SLACK_FIND_USER_BY_EMAIL_ADDRESS",
                json!({"email":email}),
                stamp,
            )
            .await
            .ok()
            .and_then(|d| d["user"]["id"].as_str().map(str::to_owned))
            .filter(|id| valid_channel(id)),
        None => None,
    };
    tools.require(stamp).map_err(|_| ())?;
    let list = tools
        .tool_at(
            "SLACK",
            "SLACK_LIST_CONVERSATIONS",
            json!({"types":"public_channel,private_channel","exclude_archived":true,"limit":200}),
            stamp,
        )
        .await
        .map_err(|_| ())?;
    let mut channels: Vec<(String, String)> = list["channels"]
        .as_array()
        .into_iter()
        .flatten()
        // Membership must be stated: a missing flag is not membership.
        .filter(|c| c["is_member"] == true && c["is_archived"] != true)
        .filter_map(|c| {
            let id = c["id"].as_str().filter(|id| valid_channel(id))?;
            Some((id.to_owned(), c["name"].as_str().unwrap_or(id).to_owned()))
        })
        .collect();
    channels.sort_by(|a, b| a.1.cmp(&b.1));
    tools.require(stamp).map_err(|_| ())?;
    Ok(SlackTargets { me, channels })
}
/// Settings with a saved Slack destination that no longer validates removed
/// (and the removal saved). Unreachable Slack keeps it saved but unused.
async fn checked_settings(s: &Meetings) -> Result<(Settings, Option<String>)> {
    let mut settings = load_settings(s)?;
    let Some(channel) = settings.slack_channel.clone() else {
        return Ok((settings, None));
    };
    match slack_targets(s).await {
        Ok(targets) if targets.allows(&channel) => Ok((settings, Some(channel))),
        Ok(_) => {
            settings.slack_channel = None;
            write(&settings_path(s), &settings)?;
            Ok((settings, None))
        }
        Err(()) => Ok((settings, None)),
    }
}

pub(super) async fn get_settings(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    Ok(Json(
        serde_json::to_value(checked_settings(&s).await?.0)
            .map_err(|_| Failure("could not serialize sharing settings"))?,
    ))
}

#[derive(Deserialize)]
pub(super) struct ConnectBody {
    toolkit: String,
}
/// Starts connecting Gmail, Google Calendar or Slack for this account on the server (which decides
/// the account from the device sign-in): the page to open in the browser. The card picks the new
/// link up on its next read. An Err means "not available here".
pub(super) async fn connect(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Json(body): Json<ConnectBody>,
) -> Result<Json<Value>> {
    if phone.is_some() {
        return Err(Failure("connecting is available on this Mac only"));
    }
    let toolkit = body.toolkit.to_ascii_uppercase();
    if !connections::APPS.contains(&toolkit.as_str()) {
        return Err(Failure("unsupported toolkit"));
    }
    let url = s
        .share
        .tools(&s)
        .connect(&toolkit)
        .await
        .map_err(|_| Failure("could not start connecting"))?;
    Ok(Json(json!({"url": url})))
}
pub(super) async fn set_settings(
    State(s): State<MeetingsApp>,
    Json(settings): Json<Settings>,
) -> Result<Json<Value>> {
    if let Some(channel) = settings.slack_channel.as_deref() {
        let allowed = valid_channel(channel)
            && slack_targets(&s)
                .await
                .is_ok_and(|targets| targets.allows(channel));
        if !allowed {
            return Err(Failure("invalid Slack channel"));
        }
    }
    write(&settings_path(&s), &settings)?;
    Ok(Json(json!(settings)))
}

/// Slack destinations: the user's own DM and the channels they are in.
pub(super) async fn slack(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    if !s.share.fresh(&s).await.connected("SLACK") {
        return Ok(Json(json!({"connected":false,"me":null,"channels":[]})));
    }
    let targets = slack_targets(&s)
        .await
        .map_err(|_| Failure("could not read Slack channels"))?;
    let channels: Vec<Value> = targets
        .channels
        .iter()
        .map(|(id, name)| json!({"id":id,"name":name}))
        .collect();
    Ok(Json(
        json!({"connected":true,"me":targets.me,"channels":channels}),
    ))
}

/// The relay claim, when another device made it.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TargetKind {
    Gmail,
    Slack,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TargetState {
    Pending,
    Failed,
    Unknown,
    Sent,
}

#[derive(Clone, Serialize, Deserialize)]
struct WireTarget {
    kind: TargetKind,
    address: String,
    state: TargetState,
    #[serde(skip_serializing_if = "Option::is_none")]
    receipt: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct WireLedger {
    pub(super) key: String,
    targets: Vec<WireTarget>,
}

impl WireLedger {
    pub(super) fn read(value: &Value) -> Option<Self> {
        let ledger: Self = serde_json::from_str(value.as_str()?).ok()?;
        (!ledger.key.trim().is_empty()
            && !ledger.targets.is_empty()
            && ledger
                .targets
                .iter()
                .all(|target| !target.address.trim().is_empty()))
        .then_some(ledger)
    }

    pub(super) fn merge(&mut self, incoming: &Self) {
        for target in &incoming.targets {
            if let Some(saved) = self.targets.iter_mut().find(|saved| {
                target.kind == saved.kind && target.address.eq_ignore_ascii_case(&saved.address)
            }) {
                if target.state > saved.state {
                    *saved = target.clone();
                } else if target.state == saved.state && saved.receipt.is_none() {
                    saved.receipt.clone_from(&target.receipt);
                }
            } else {
                self.targets.push(target.clone());
            }
        }
    }

    pub(super) fn write(&self, wire: &mut Value) {
        wire["sharedReceipts"] = json!(serde_json::to_string(self).expect("serializable receipts"));
        let emails = self
            .targets
            .iter()
            .filter(|target| target.kind == TargetKind::Gmail && target.state == TargetState::Sent)
            .map(|target| target.address.as_str())
            .collect::<Vec<_>>();
        let slack = self
            .targets
            .iter()
            .find(|target| target.kind == TargetKind::Slack && target.state == TargetState::Sent)
            .map(|target| target.address.as_str());
        if !emails.is_empty() {
            wire["sharedTo"] = json!(emails.join(", "));
        }
        if let Some(channel) = slack {
            wire["sharedSlackChannel"] = json!(channel);
        }
    }
}

fn local_claim_key(id: Uuid, at: i64) -> String {
    format!("desktop:{id}:{at}")
}

fn claimed_at(shared: &Shared) -> Option<i64> {
    sync::share_timestamp(&json!(shared.claimed_at))
}

pub(super) fn project(s: &Meetings, id: Uuid, wire: &mut Value) {
    let shared = match load(s, id) {
        Ok(Some(shared)) => shared,
        Ok(None) => return,
        Err(_) => {
            wire["sharedNeedsReconciliation"] = json!(true);
            if sync::share_timestamp(&wire["sharedAt"]).is_none() {
                wire["sharedAt"] = json!(0);
            }
            return;
        }
    };
    let Some(at) = claimed_at(&shared) else {
        if shared.claimed_at.is_some()
            || shared
                .emails
                .iter()
                .chain(shared.slack.as_ref())
                .any(|d| d.started_at.is_some() || d.delivered())
        {
            wire["sharedNeedsReconciliation"] = json!(true);
            if sync::share_timestamp(&wire["sharedAt"]).is_none() {
                wire["sharedAt"] = json!(0);
            }
        }
        return;
    };
    let target = |kind, d: &Delivery| WireTarget {
        kind,
        address: d.to.clone(),
        state: if d.delivered() {
            TargetState::Sent
        } else if d.unknown() {
            TargetState::Unknown
        } else if d.error.is_some() {
            TargetState::Failed
        } else {
            TargetState::Pending
        },
        receipt: d.receipt.clone(),
    };
    let ledger = WireLedger {
        key: local_claim_key(id, at),
        targets: shared
            .emails
            .iter()
            .map(|d| target(TargetKind::Gmail, d))
            .chain(shared.slack.as_ref().map(|d| target(TargetKind::Slack, d)))
            .collect(),
    };
    let previous = wire.clone();
    wire["sharedAt"] = json!(at);
    ledger.write(wire);
    sync::merge_share_fields(wire, &previous);
}

async fn save_share(s: &Meetings, id: Uuid, shared: &Shared) -> Result<()> {
    let _worker = s.worker.lock().await;
    let m = s.get(id)?;
    write(&s.folder(id).join("share.json"), shared)?;
    s.recent
        .write()
        .map_err(|_| Failure("could not index local meetings"))?
        .insert((m.created_at, m.id), IndexedMeeting::new(s, &m));
    Ok(())
}

fn foreign_claim(m: &Meeting, shared: Option<&Shared>) -> Option<Value> {
    let remote = sync::wire(m).filter(|wire| sync::share_claim(wire))?;
    let ledger = WireLedger::read(&remote["sharedReceipts"]);
    let at = sync::share_timestamp(&remote["sharedAt"]);
    if let Some(shared) = shared
        && let Some(local) = claimed_at(shared)
        && at == Some(local)
        && remote["sharedNeedsReconciliation"] != true
        && (ledger
            .as_ref()
            .is_some_and(|l| l.key == local_claim_key(m.id, local))
            || (ledger.is_none() && remote["sharedAt"].as_str() == shared.claimed_at.as_deref()))
    {
        return None;
    }
    let status = if at.is_none() || remote["sharedNeedsReconciliation"] == true {
        "uncertain"
    } else if let Some(ledger) = &ledger {
        if ledger
            .targets
            .iter()
            .all(|target| target.state == TargetState::Sent)
        {
            "complete"
        } else if ledger
            .targets
            .iter()
            .any(|target| target.state == TargetState::Sent)
        {
            "partial"
        } else if ledger
            .targets
            .iter()
            .any(|target| target.state == TargetState::Unknown)
        {
            "uncertain"
        } else if ledger
            .targets
            .iter()
            .all(|target| target.state == TargetState::Failed)
        {
            "failed"
        } else {
            "claimed"
        }
    } else {
        "uncertain"
    };
    Some(
        json!({"status":status,"sharedAt": at,"sharedTo":remote["sharedTo"],
        "sharedSlackChannel":remote["sharedSlackChannel"],"targets":ledger.map(|l| l.targets)}),
    )
}

/// What the card needs: past deliveries, or default recipients for a new approval.
pub(super) async fn state(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    let m = s.get(id)?;
    let mut shared = load(&s, id)?;
    // Nothing is sending while the lock is free: a claim without a result was cut off.
    if let (Ok(_idle), Some(sh)) = (s.share.lock.try_lock(), shared.as_mut()) {
        for d in sh.emails.iter_mut().chain(sh.slack.as_mut()) {
            if d.in_flight() {
                d.error = Some(UNKNOWN.into());
            }
        }
    }
    if let Some(elsewhere) = foreign_claim(&m, shared.as_ref()).or_else(|| {
        if !sync::locally_authored_for_sharing(&s, &m) {
            Some(json!({"status":"remote"}))
        } else {
            m.relay
                .as_ref()
                .filter(|r| r.local_author.is_none())
                .map(|_| json!({"status":"upgrade"}))
        }
    }) {
        return Ok(Json(
            json!({"elsewhere":elsewhere,"recipients":[],"autoSend":false,
            "gmail":false,"slack":false,"canConnect":false}),
        ));
    }
    let tools = s.share.tools(&s);
    let stamp = tools.stamp()?;
    let usable = |app: &'static str| async move {
        if tools.choices().is_none() {
            return tools.connected(app);
        }
        connections::check(tools, true, app).await.state == "connected"
    };
    let (gmail, slack) = tokio::join!(usable("GMAIL"), usable("SLACK"));
    tools.require(stamp)?;
    let sender = tools.sender()?;
    let (settings, channel) = if shared.is_none() && slack {
        checked_settings(&s).await?
    } else {
        (load_settings(&s)?, None)
    };
    let mut recipients = vec![];
    let mut suggestion = None;
    if shared.is_none() && gmail {
        let me = s.share.owner(&s).await;
        recipients.extend(me.clone());
        if settings.recipients == Rule::Attendees {
            let (start, end) = m.recording_window.map_or_else(
                || {
                    (
                        m.created_at
                            .saturating_sub(m.duration_ms.clamp(60_000, i64::MAX as u64) as i64),
                        m.created_at,
                    )
                },
                |window| (window.started_at_ms, window.ended_at_ms),
            );
            let items = tools.calendar(start, end).await;
            // A legacy timestamp or another profile's calendar can only suggest.
            let (matched, suggested) = attendees(
                &items,
                start,
                end,
                m.recording_window.is_some() && s.chat.owner == "local",
            );
            recipients.extend(matched);
            suggestion = suggested.and_then(|(title, emails)| {
                let emails: Vec<_> = emails
                    .into_iter()
                    .filter(|e| !me.as_deref().is_some_and(|me| me.eq_ignore_ascii_case(e)))
                    .collect();
                (!emails.is_empty()).then(|| json!({"title":title,"emails":emails}))
            });
        }
    }
    tools.require(stamp)?;
    Ok(Json(json!({
        "sender":sender,
        "shared": shared,
        "recipients": normalized(recipients),
        "suggestion": suggestion,
        "slackChannel": channel,
        "autoSend": settings.auto_send,
        "gmail": gmail,
        "slack": slack,
        // Only a signed-in account can start a connection (through the server).
        "canConnect": s.chat.owner != "local",
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Approval {
    sender: Option<String>,
    subject: String,
    summary: String,
    #[serde(default)]
    recipients: Vec<String>,
    #[serde(default)]
    slack_channel: Option<String>,
    /// False records the approval only (auto-send off); a later click sends.
    send: bool,
    /// The user confirmed sending again to targets whose first send is unknown.
    #[serde(default)]
    resend_unknown: bool,
    /// The meeting as a PDF, attached to each email. Slack posts carry the text only.
    #[serde(default)]
    attachment: Option<AttachmentInput>,
}
#[derive(Deserialize)]
pub(super) struct AttachmentInput {
    name: String,
    /// Base64 bytes.
    data: String,
}

/// The approval click. Each address and channel goes out at most once:
/// a recorded `sentAt` is never sent again, whatever the caller asks, and an
/// unknown outcome is sent again only with `resendUnknown`.
pub(super) async fn approve(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    Json(a): Json<Approval>,
) -> Result<Json<Value>> {
    let m = s.get(id)?;
    if m.phase != Phase::Complete || m.notes.is_none() {
        return Err(Failure("meeting notes are not ready"));
    }
    let subject = a.subject.trim();
    if subject.is_empty() || subject.chars().count() > 300 || subject.contains(['\r', '\n']) {
        return Err(Failure("invalid subject"));
    }
    if a.summary.trim().is_empty() || a.summary.len() > MAX_SUMMARY {
        return Err(Failure("invalid summary"));
    }
    let recipients = normalized(a.recipients);
    if recipients.len() > MAX_RECIPIENTS || !recipients.iter().all(|r| valid_email(r)) {
        return Err(Failure("invalid recipient"));
    }
    let channel = a
        .slack_channel
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty());
    if channel.as_deref().is_some_and(|c| !valid_channel(c)) {
        return Err(Failure("invalid Slack channel"));
    }
    if recipients.is_empty() && channel.is_none() {
        return Err(Failure("no recipient"));
    }
    let attachment = a.attachment.as_ref().map(Attachment::pdf).transpose()?;
    let _sending = s.share.lock.lock().await;
    // A meeting may have changed while this request waited. Incoming relay commits
    // use the same lock, so an old view cannot authorize an external request.
    let m = s.get(id)?;
    if m.phase != Phase::Complete || m.notes.is_none() {
        return Err(Failure("meeting notes are not ready"));
    }
    let mut shared = load(&s, id)?.unwrap_or_default();
    let tools = s.share.tools(&s);
    let stamp = tools.stamp()?;
    if a.sender != tools.sender()? || (shared.sender.is_some() && shared.sender != a.sender) {
        return Err(Failure(CHANGED));
    }
    shared.sender = a.sender;
    tools.require(stamp)?;
    if foreign_claim(&m, Some(&shared)).is_some() {
        return Err(Failure(
            "meeting sharing needs reconciliation on the source device",
        ));
    }
    if m.relay.as_ref().is_some_and(|r| r.local_author.is_none()) {
        return Err(Failure(
            "reconnect an updated iPhone before sharing this meeting",
        ));
    }
    if !sync::locally_authored_for_sharing(&s, &m) {
        return Err(Failure(
            "approve and send on the device that created this meeting",
        ));
    }
    if shared.claimed_at.is_some() && claimed_at(&shared).is_none() {
        return Err(Failure("meeting sharing needs reconciliation"));
    }
    // Under the lock nothing is in flight: a claim without a result was cut off.
    for d in shared.emails.iter_mut().chain(shared.slack.as_mut()) {
        if d.in_flight() {
            d.error = Some(UNKNOWN.into());
        }
    }
    // The text is fixed once anything may have gone out, so a resend is the same message.
    if !shared
        .emails
        .iter()
        .chain(shared.slack.as_ref())
        .any(|d| d.delivered() || d.unknown())
    {
        shared.subject = subject.into();
        shared.summary = a.summary;
    }
    shared.approved_at.get_or_insert_with(now);
    let wanted = |d: &Delivery| !d.delivered() && (!d.unknown() || a.resend_unknown);
    let mut queue = vec![];
    for to in recipients {
        let index = match shared
            .emails
            .iter()
            .position(|d| d.to.eq_ignore_ascii_case(&to))
        {
            Some(i) => i,
            None => {
                shared.emails.push(Delivery::new(to));
                shared.emails.len() - 1
            }
        };
        if wanted(&shared.emails[index]) {
            queue.push(Some(index));
        }
    }
    if let Some(channel) = channel {
        match &shared.slack {
            Some(d) if d.delivered() => {}
            // An unknown Slack post is kept on record, never replaced by another channel.
            Some(d) if d.unknown() && !(a.resend_unknown && d.to == channel) => {}
            Some(d) if d.to == channel => queue.push(None),
            _ => {
                shared.slack = Some(Delivery::new(channel));
                queue.push(None);
            }
        }
    }
    save_share(&s, id, &shared).await?;
    if !a.send || queue.is_empty() {
        return Ok(Json(json!(shared)));
    }
    // Save the claim before any external request. The library projects this ledger even
    // when the meeting has never been edited by a phone.
    let claimed_at = match shared.claimed_at.clone() {
        Some(claim) => claim,
        None => jiff::Timestamp::from_millisecond(now())
            .map_err(|_| Failure("could not timestamp meeting share"))?
            .to_string(),
    };
    shared.claimed_at = Some(claimed_at);
    save_share(&s, id, &shared).await?;
    let body = html(&shared.subject, &shared.summary, m.created_at);
    let text = format!("**{}**\n\n{}", shared.subject, shared.summary);
    // The PDF is uploaded once for every email in this click. If that fails the emails are not
    // sent (they stay retryable); a Slack post still goes.
    let mut uploaded = None;
    let mut upload_failed = None;
    if let Some(file) = &attachment
        && queue.iter().any(Option::is_some)
    {
        tools.require(stamp)?;
        match tools.upload("GMAIL", "GMAIL_SEND_EMAIL", stamp, file).await {
            Ok(value) => {
                uploaded = Some(value);
                shared.attachment = Some(file.record());
            }
            Err(e) => upload_failed = Some(e.message),
        }
    }
    for target in queue {
        tools.require(stamp)?;
        // Re-check the Slack destination against Slack itself right before posting.
        let refused = match target {
            Some(_) => false,
            None => {
                let to = shared
                    .slack
                    .as_ref()
                    .map(|d| d.to.clone())
                    .unwrap_or_default();
                !slack_targets(&s)
                    .await
                    .is_ok_and(|targets| targets.allows(&to))
            }
        };
        let (subject, summary) = (shared.subject.clone(), shared.summary.clone());
        tools.require(stamp)?;
        let delivery = match target {
            Some(i) => &mut shared.emails[i],
            None => shared
                .slack
                .as_mut()
                .ok_or(Failure("missing Slack delivery"))?,
        };
        let already_uncertain = delivery.unknown();
        if refused {
            if !already_uncertain {
                delivery.error = Some("This Slack destination is not allowed".into());
            }
            save_share(&s, id, &shared).await?;
            continue;
        }
        if let (Some(_), Some(message)) = (target, &upload_failed) {
            if !already_uncertain {
                delivery.error = Some(message.clone());
            }
            save_share(&s, id, &shared).await?;
            continue;
        }
        let kind = if target.is_some() { "gmail" } else { "slack" };
        // The pending claim, with its key, is on disk before Composio is called.
        delivery.key = Some(idempotency_key(id, kind, &delivery.to, &subject, &summary));
        delivery.started_at = Some(now());
        delivery.error = None;
        let to = delivery.to.clone();
        save_share(&s, id, &shared).await?;
        tools.require(stamp)?;
        let result = match target {
            Some(_) => {
                let mut args = json!({"recipient_email":to,"subject":shared.subject,"body":body,"is_html":true});
                if let Some(file) = &uploaded {
                    args["attachment"] = file.clone();
                }
                tools
                    .tool_at("GMAIL", "GMAIL_SEND_EMAIL", args, stamp)
                    .await
            }
            None => {
                tools
                    .tool_at(
                        "SLACK",
                        "SLACK_SEND_MESSAGE",
                        json!({"channel":to,"markdown_text":text}),
                        stamp,
                    )
                    .await
            }
        };
        tools.require(stamp)?;
        let delivery = match target {
            Some(i) => &mut shared.emails[i],
            None => shared
                .slack
                .as_mut()
                .ok_or(Failure("missing Slack delivery"))?,
        };
        match result {
            Ok(data) => {
                delivery.sent_at = Some(now());
                delivery.receipt = receipt(&data);
            }
            Err(e) if e.maybe_sent || already_uncertain => delivery.error = Some(UNKNOWN.into()),
            Err(e) => delivery.error = Some(e.message),
        }
        save_share(&s, id, &shared).await?;
    }
    Ok(Json(json!(shared)))
}

/// No connections at all, so tests never reach this Mac's calendar or a real Composio key.
#[cfg(test)]
pub(super) struct Offline;
#[cfg(test)]
#[async_trait]
impl Connections for Offline {
    fn connected(&self, _: &str) -> bool {
        false
    }
    async fn tool(&self, _: &str, _: &str, _: Value) -> std::result::Result<Value, ToolError> {
        Err(ToolError::not_sent("offline"))
    }
    async fn calendar(&self, _start: i64, _end: i64) -> Vec<arca_connectors::Item> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, service_with};
    use super::*;
    use tempfile::tempdir;

    /// Records sends only. `fail` rejects before anything goes out; `lost`
    /// behaves like a timeout, where the message may have gone out.
    #[derive(Default)]
    struct Fake {
        calls: std::sync::Mutex<Vec<(String, Value)>>,
        fail: std::sync::Mutex<Vec<String>>,
        lost: std::sync::Mutex<Vec<String>>,
        events: Vec<arca_connectors::Item>,
        uploads: std::sync::Mutex<Vec<(String, String, usize)>>,
        refuse_upload: std::sync::atomic::AtomicBool,
    }
    #[async_trait]
    impl Connections for Fake {
        fn connected(&self, _: &str) -> bool {
            true
        }
        async fn tool(
            &self,
            _: &str,
            slug: &str,
            args: Value,
        ) -> std::result::Result<Value, ToolError> {
            match slug {
                "GMAIL_GET_PROFILE" => {
                    return Ok(json!({"response_data":{"emailAddress":"owner@example.com"}}));
                }
                "SLACK_FIND_USER_BY_EMAIL_ADDRESS" => {
                    return Ok(json!({"user":{"id":"U0SELF"}}));
                }
                "SLACK_LIST_CONVERSATIONS" => {
                    return Ok(json!({"channels":[
                        {"id":"C0TEAM","name":"team","is_member":true},
                        {"id":"C0LEFT","name":"left","is_member":false},
                        {"id":"C0NOFLAG","name":"no-flag"},
                    ]}));
                }
                _ => {}
            }
            self.calls.lock().unwrap().push((slug.into(), args.clone()));
            let to = args["recipient_email"]
                .as_str()
                .or(args["channel"].as_str())
                .unwrap_or_default();
            if self.fail.lock().unwrap().iter().any(|f| f == to) {
                return Err(ToolError::not_sent("GMAIL refused the message (HTTP 200)"));
            }
            if self.lost.lock().unwrap().iter().any(|f| f == to) {
                return Err(ToolError {
                    message: "could not reach Composio".into(),
                    maybe_sent: true,
                    cause: Cause::Unreached,
                });
            }
            Ok(json!({"id":format!("msg-{}", self.calls.lock().unwrap().len())}))
        }
        async fn upload(
            &self,
            toolkit: &str,
            slug: &str,
            _stamp: [u64; 4],
            file: &Attachment,
        ) -> std::result::Result<Value, ToolError> {
            if self.refuse_upload.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(ToolError::not_sent("could not upload the attachment"));
            }
            self.uploads
                .lock()
                .unwrap()
                .push((toolkit.into(), slug.into(), file.bytes.len()));
            Ok(json!({"name":file.name,"mimetype":file.mimetype,"s3key":"fixture/key"}))
        }
        async fn calendar(&self, _start: i64, _end: i64) -> Vec<arca_connectors::Item> {
            self.events
                .iter()
                .map(|e| arca_connectors::Item {
                    account: e.account.clone(),
                    id: e.id.clone(),
                    at: e.at,
                    body: e.body.clone(),
                    participants: e.participants.clone(),
                    candidates: vec![],
                    reference: e.reference.clone(),
                })
                .collect()
        }
    }
    fn event(at: i64, end: i64, emails: &[&str]) -> arca_connectors::Item {
        arca_connectors::Item {
            account: "a".into(),
            id: at.to_string(),
            at,
            body: "Sync".into(),
            participants: emails
                .iter()
                .map(|e| json!({"name":"x","email":e}))
                .collect(),
            candidates: vec![],
            reference: json!({"endAt": end}),
        }
    }
    fn approval(recipients: &[&str], slack: Option<&str>, send: bool) -> Approval {
        Approval {
            sender: None,
            subject: "Review".into(),
            summary: "Ship it.\n\n## Decisions\n- We decided to ship.".into(),
            recipients: recipients.iter().map(|r| r.to_string()).collect(),
            slack_channel: slack.map(str::to_owned),
            send,
            resend_unknown: false,
            attachment: None,
        }
    }
    fn complete(s: &MeetingsApp) -> Meeting {
        let mut m = fixture(s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        m
    }
    fn add_relay(s: &MeetingsApp, m: &Meeting, wire: Value) {
        let path = s.folder(m.id).join("meeting.json");
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["relay"] = json!({"wire":wire,"projection":{}});
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    }
    async fn send(s: &MeetingsApp, m: &Meeting, a: Approval) -> Result<Value> {
        approve(State(s.clone()), Path(m.id), Json(a))
            .await
            .map(|j| j.0)
    }

    #[tokio::test]
    async fn approving_sends_each_recipient_once_and_retries_only_the_failed_one() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        fake.fail.lock().unwrap().push("bad@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let first = send(
            &s,
            &m,
            approval(
                &["Owner@example.com", "owner@example.com ", "bad@example.com"],
                Some("U0SELF"),
                true,
            ),
        )
        .await
        .unwrap();
        assert!(first["emails"][0]["sentAt"].is_i64());
        assert_eq!(first["emails"][0]["receipt"], "msg-1");
        assert_eq!(
            first["emails"][1]["error"],
            "GMAIL refused the message (HTTP 200)"
        );
        assert_eq!(first["slack"]["receipt"], "msg-3");
        assert_eq!(fake.calls.lock().unwrap().len(), 3);
        let body = fake.calls.lock().unwrap()[0].1["body"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(body.contains("<h3>Decisions</h3>") && body.contains("• We decided to ship."));
        // A retry (or a relaunch replaying the click) never resends delivered targets.
        fake.fail.lock().unwrap().clear();
        let again = send(
            &s,
            &m,
            approval(
                &["owner@example.com", "bad@example.com"],
                Some("U0SELF"),
                true,
            ),
        )
        .await
        .unwrap();
        {
            let calls = fake.calls.lock().unwrap();
            assert_eq!(calls.len(), 4);
            assert_eq!(calls[3].1["recipient_email"], "bad@example.com");
        }
        assert!(again["emails"][1]["sentAt"].is_i64());
        assert!(again["emails"][1]["error"].is_null());
        // Persisted per meeting: the card reads the same state after a restart.
        let reopened = service_with(dir.path(), Share::new(fake.clone()));
        let read = state(State(reopened), Path(m.id)).await.unwrap().0;
        assert_eq!(read["shared"]["emails"].as_array().unwrap().len(), 2);
        assert!(read["recipients"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn nothing_is_sent_before_approval_or_when_auto_send_is_off() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake {
            events: vec![
                event(0, 24 * 3_600_000, &["allday@example.com"]),
                event(1_000_000, 4_000_000, &["guest@example.com", "not an email"]),
            ],
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.created_at = 3_500_000;
        m.duration_ms = 2_000_000;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: 1_500_000,
            ended_at_ms: 3_500_000,
        });
        s.save(&m).unwrap();
        let read = state(State(s.clone()), Path(m.id)).await.unwrap().0;
        assert_eq!(
            read["recipients"],
            json!(["owner@example.com", "guest@example.com"])
        );
        assert!(read["suggestion"].is_null());
        assert_eq!(read["autoSend"], true);
        assert!(read["shared"].is_null());
        write(
            &settings_path(&s),
            &Settings {
                auto_send: false,
                recipients: Rule::Me,
                slack_channel: None,
            },
        )
        .unwrap();
        let read = state(State(s.clone()), Path(m.id)).await.unwrap().0;
        assert_eq!(read["recipients"], json!(["owner@example.com"]));
        let held = send(&s, &m, approval(&["owner@example.com"], None, false))
            .await
            .unwrap();
        assert!(held["approvedAt"].is_i64());
        assert!(held["emails"][0]["sentAt"].is_null());
        assert!(fake.calls.lock().unwrap().is_empty());
        for bad in [
            approval(&["x@example.com\r\nBcc: y@example.com"], None, true),
            approval(&[], Some("C1;rm"), true),
            approval(&[], None, true),
        ] {
            assert!(send(&s, &m, bad).await.is_err());
        }
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn a_signed_in_account_never_preselects_calendar_attendees_only_suggests_them() {
        let close = event(1_000_000, 4_000_000, &["guest@example.com"]);
        let (picked, suggested) = attendees(&[close], 1_500_000, 3_500_000, false);
        assert!(picked.is_empty());
        assert_eq!(
            suggested,
            Some(("Sync".to_owned(), vec!["guest@example.com".to_owned()]))
        );
    }

    #[test]
    fn attendees_are_preselected_only_for_one_close_matching_event() {
        let (start, end) = (1_500_000, 3_500_000);
        let close = event(1_000_000, 4_000_000, &["guest@example.com"]);
        let (picked, suggested) = attendees(&[close], start, end, true);
        assert_eq!(picked, vec!["guest@example.com"]);
        assert!(suggested.is_none());
        // One overlapping event, but it runs an hour past the recording.
        let long = event(1_500_000, 7_200_000, &["late@example.com"]);
        let (picked, suggested) = attendees(&[long], start, end, true);
        assert!(picked.is_empty());
        assert_eq!(
            suggested,
            Some(("Sync".into(), vec!["late@example.com".into()]))
        );
        // Two overlapping events: suggest the larger overlap, select nobody.
        let a = event(1_000_000, 4_000_000, &["a@example.com"]);
        let b = event(3_000_000, 6_000_000, &["b@example.com"]);
        let (picked, suggested) = attendees(&[b, a], start, end, true);
        assert!(picked.is_empty());
        assert_eq!(suggested.unwrap().1, vec!["a@example.com".to_owned()]);
        // Nothing overlapping: nothing at all.
        let far = event(10_000_000, 11_000_000, &["far@example.com"]);
        assert_eq!(attendees(&[far], start, end, true), (vec![], None));
    }

    #[test]
    fn a_call_that_starts_late_inside_its_booked_slot_still_fills_the_guest() {
        // 12/4: booked 23:30-24:00, the guest ran late, recorded 23:51-24:00 (9 minutes).
        let (slot, min) = (1_796_394_600_000_i64, 60_000);
        let booked = event(slot, slot + 30 * min, &["brian@heybaro.com"]);
        let end = slot + 30 * min + 21_267;
        let (picked, suggested) = attendees(&[booked], end - 548_981, end, true);
        assert_eq!(picked, vec!["brian@heybaro.com"]);
        assert!(suggested.is_none());
        // A recording that runs well past its slot is another meeting: suggest only.
        let early = event(slot, slot + 30 * min, &["brian@heybaro.com"]);
        let (picked, _) = attendees(&[early], slot + 30 * min, slot + 60 * min, true);
        assert!(picked.is_empty());
        // A short recording early in a long block is not that block's meeting.
        let block = event(slot, slot + 4 * 60 * min, &["team@example.com"]);
        let (picked, _) = attendees(&[block], slot + 30 * min, slot + 60 * min, true);
        assert!(picked.is_empty());
    }

    #[tokio::test]
    async fn recovered_recording_uses_its_own_event_and_legacy_timing_only_suggests() {
        let day = 86_400_000;
        let start = 1_796_394_600_000;
        let end = start + 1_800_000;
        let temp = tempdir().unwrap();
        let s = service_with(
            temp.path(),
            Share::new(Arc::new(Fake {
                events: vec![
                    event(start, end, &["original@example.com"]),
                    event(start + day, end + day, &["unrelated@example.com"]),
                ],
                ..Default::default()
            })),
        );
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.created_at = start;
        m.duration_ms = 1_800_000;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: start,
            ended_at_ms: end,
        });
        s.save(&m).unwrap();
        let read = state(State(s.clone()), Path(m.id)).await.unwrap().0;
        assert_eq!(
            read["recipients"],
            json!(["owner@example.com", "original@example.com"])
        );
        assert_eq!(
            invited(&s, &m).await.unwrap()["invited"][0]["email"],
            "original@example.com"
        );

        // An older record only carries the queue/recovery timestamp. It must not select guests.
        m.recording_window = None;
        m.created_at = end + day;
        s.save(&m).unwrap();
        let read = state(State(s.clone()), Path(m.id)).await.unwrap().0;
        assert_eq!(read["recipients"], json!(["owner@example.com"]));
        assert_eq!(
            read["suggestion"]["emails"],
            json!(["unrelated@example.com"])
        );
        assert!(invited(&s, &m).await.is_none());
    }

    #[test]
    fn google_calendar_events_read_like_the_mac_calendar() {
        let data = json!({"items":[
            {"id":"e1","summary":"Brian Cho <> 민성님","status":"confirmed",
             "start":{"dateTime":"2026-12-04T23:30:00+09:00"},"end":{"dateTime":"2026-12-05T00:00:00+09:00"},
             "attendees":[{"email":"brian@heybaro.com","responseStatus":"accepted"},
                          {"email":"me@thezonebio.com","self":true,"responseStatus":"accepted"}]},
            {"id":"e2","summary":"All day","start":{"date":"2026-11-01"},"end":{"date":"2027-02-01"}},
            {"id":"e3","summary":"Gone","status":"cancelled",
             "start":{"dateTime":"2026-12-04T10:00:00Z"},"end":{"dateTime":"2026-12-04T11:00:00Z"}},
            {"id":"e4","summary":"Declined","start":{"dateTime":"2026-12-04T10:00:00Z"},"end":{"dateTime":"2026-12-04T11:00:00Z"},
             "attendees":[{"email":"me@thezonebio.com","self":true,"responseStatus":"declined"}]}
        ]});
        let items = google_events(&data);
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].reference["allDay"], true);
        assert_eq!(items[0].at, 1_796_394_600_000);
        assert_eq!(items[0].reference["endAt"], 1_796_396_400_000_i64);
        assert_eq!(items[0].body, "Brian Cho <> 민성님");
        assert_eq!(
            items[0].participants,
            vec![json!({"name":"brian@heybaro.com","email":"brian@heybaro.com"})]
        );
        // Composio may wrap the list.
        assert_eq!(google_events(&json!({"response_data": data})).len(), 2);
    }

    #[tokio::test]
    async fn the_booked_guest_is_named_for_the_notes_and_filled_on_the_card() {
        let dir = tempdir().unwrap();
        let slot = 1_796_394_600_000_i64;
        let fake = Arc::new(Fake {
            events: vec![event(slot, slot + 1_800_000, &["brian@heybaro.com"])],
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.created_at = slot + 1_821_267;
        m.duration_ms = 548_981;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: m.created_at - m.duration_ms as i64,
            ended_at_ms: m.created_at,
        });
        s.save(&m).unwrap();
        let named = invited(&s, &m).await.unwrap();
        assert_eq!(named["title"], "Sync");
        assert_eq!(named["invited"][0]["email"], "brian@heybaro.com");
        let read = state(State(s), Path(m.id)).await.unwrap().0;
        assert_eq!(
            read["recipients"],
            json!(["owner@example.com", "brian@heybaro.com"])
        );
    }

    #[tokio::test]
    async fn calendar_and_transcript_participants_survive_reload_without_speakers_or_a_topic() {
        let dir = tempdir().unwrap();
        let slot = 1_796_394_600_000;
        let mut booked = event(slot, slot + 1_800_000, &[]);
        booked.participants = vec![
            json!({"name":"승호","email":"guest@example.invalid"}),
            json!({"name":"승호","email":"GUEST@example.invalid"}),
            json!({"name":"Recording Owner","email":"owner@example.com"}),
        ];
        booked.reference["recorder"] = json!({"name":"박민성"});
        let s = service_with(
            dir.path(),
            Share::new(Arc::new(Fake {
                events: vec![booked],
                ..Default::default()
            })),
        );
        let mut m = fixture(&s);
        m.created_at = slot + 1_800_000;
        m.duration_ms = 1_800_000;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: slot,
            ended_at_ms: m.created_at,
        });
        m.segments[0].text = "박민성입니다. 승호님 들어오셨네요. 준호가 말합니다.".into();
        m.notes = None;
        write(
            &s.dir.join("preferences.json"),
            &Preferences {
                disabled: true,
                ..Default::default()
            },
        )
        .unwrap();
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        assert_eq!(meeting_row(&saved)["people"], json!(["승호"]));
        assert!(saved.participants.unwrap()[0].person_id.is_some());
        let raw = json!({"title":"Planning","tldr":"Plans for Friday.","topics":[],"decisions":[],"promises":[],
            "participants":[{"name":"준호","segment":0},{"name":"승호","segment":0},{"name":"박민성","segment":0},{"name":"Absent","segment":0},{"name":"준호","segment":99}]}).to_string();
        let draft = notes::parse_note_text(&raw, 0..1).unwrap();
        participants::Context::load(&s, &m)
            .await
            .unwrap()
            .collect(&mut m, draft.participants);
        m.notes = Some(draft.notes);
        for _ in 0..2 {
            notes::persist(&s, &mut m).unwrap();
            s.save(&m).unwrap();
            m = s.get(m.id).unwrap();
            assert_eq!(meeting_row(&m)["people"], json!(["승호", "준호"]));
            let people = json!(m.participants);
            assert_eq!(people[0]["source"], "calendar");
            assert_eq!(people[0]["email"], "guest@example.invalid");
            assert_eq!(people[1]["source"], "transcript");
            for p in people.as_array().unwrap() {
                let page = s
                    .chat
                    .memory
                    .entity_json(p["personId"].as_str().unwrap())
                    .unwrap();
                assert_eq!(page["entity"]["name"], p["name"]);
                assert_eq!(page["events"].as_array().unwrap().len(), 1);
                assert_eq!(page["events"][0]["meetingId"], json!(m.id));
            }
        }
    }

    #[tokio::test]
    async fn a_meeting_that_ends_early_keeps_its_guests_in_the_notes_but_not_as_recipients() {
        let start = 1_800_000_000_000;
        let temp = tempdir().unwrap();
        let s = service_with(
            temp.path(),
            Share::new(Arc::new(Fake {
                events: vec![event(start, start + 3_600_000, &["guest@example.com"])],
                ..Default::default()
            })),
        );
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.created_at = start;
        m.duration_ms = 1_200_000;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: start,
            ended_at_ms: start + 1_200_000,
        });
        s.save(&m).unwrap();
        let _ = super::super::live_event::name(
            State(s.clone()),
            None,
            Json(
                serde_json::from_value(json!({"email":"guest@example.com","name":"Rowan"}))
                    .unwrap(),
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            invited(&s, &m).await.unwrap()["invited"],
            json!([{"name":"Rowan","email":"guest@example.com"}])
        );
        let read = state(State(s), Path(m.id)).await.unwrap().0;
        assert_eq!(read["recipients"], json!(["owner@example.com"]));
    }

    #[tokio::test]
    async fn a_recording_that_ends_before_the_next_meeting_does_not_take_its_guests() {
        let start = 1_800_000_000_000;
        let next = start + 8 * 60_000;
        let temp = tempdir().unwrap();
        let s = service_with(
            temp.path(),
            Share::new(Arc::new(Fake {
                events: vec![event(next, next + 3_600_000, &["guest@example.com"])],
                ..Default::default()
            })),
        );
        let mut m = fixture(&s);
        for (minutes, lent) in [(3, false), (20, true)] {
            m.recording_window = Some(arca_audio::RecordingWindow {
                started_at_ms: start,
                ended_at_ms: start + minutes * 60_000,
            });
            assert_eq!(invited(&s, &m).await.is_some(), lent, "{minutes} minutes");
        }
    }

    #[tokio::test]
    async fn two_overlapping_events_prefill_only_me_and_suggest_the_rest() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake {
            events: vec![
                event(
                    1_000_000,
                    4_000_000,
                    &["owner@example.com", "a@example.com"],
                ),
                event(3_000_000, 6_000_000, &["b@example.com"]),
            ],
            ..Default::default()
        });
        let s = service_with(dir.path(), Share::new(fake));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.created_at = 3_500_000;
        m.duration_ms = 2_000_000;
        s.save(&m).unwrap();
        let read = state(State(s), Path(m.id)).await.unwrap().0;
        assert_eq!(read["recipients"], json!(["owner@example.com"]));
        assert_eq!(
            read["suggestion"],
            json!({"title":"Sync","emails":["a@example.com"]})
        );
    }

    #[tokio::test]
    async fn a_send_cut_off_mid_flight_is_shown_as_unknown_not_resent_silently() {
        for legacy in [None, Some(LEGACY_UNKNOWN)] {
            let dir = tempdir().unwrap();
            let fake = Arc::new(Fake::default());
            let s = service_with(dir.path(), Share::new(fake.clone()));
            let m = complete(&s);
            let mut cut = Delivery::new("owner@example.com".into());
            cut.started_at = Some(1);
            cut.error = legacy.map(str::to_owned);
            write(
                &s.folder(m.id).join("share.json"),
                &Shared {
                    approved_at: Some(1),
                    subject: "Review".into(),
                    summary: "x".into(),
                    emails: vec![cut],
                    ..Default::default()
                },
            )
            .unwrap();
            let read = state(State(s.clone()), Path(m.id)).await.unwrap().0;
            assert!(matches!(
                read["shared"]["emails"][0]["error"].as_str(),
                Some(UNKNOWN | LEGACY_UNKNOWN)
            ));
            // A plain retry that names it skips it; the unrelated new recipient goes out.
            let shared = send(
                &s,
                &m,
                approval(&["owner@example.com", "new@example.com"], None, true),
            )
            .await
            .unwrap();
            assert!(shared["emails"][0]["sentAt"].is_null());
            assert!(shared["emails"][1]["sentAt"].is_i64());
            let calls = fake.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].1["recipient_email"], "new@example.com");
            // The text was frozen by the possible delivery, not replaced by the retry's.
            assert_eq!(shared["summary"], "x");
        }
    }

    #[tokio::test]
    async fn a_timed_out_send_becomes_unknown_and_goes_again_only_when_confirmed() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        fake.lost.lock().unwrap().push("lost@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let first = send(&s, &m, approval(&["lost@example.com"], None, true))
            .await
            .unwrap();
        let lost = &first["emails"][0];
        assert_eq!(lost["error"], UNKNOWN);
        assert!(lost["startedAt"].is_i64() && lost["sentAt"].is_null());
        let key = lost["key"].as_str().unwrap().to_owned();
        assert_eq!(key.len(), 32);
        assert_eq!(
            key,
            idempotency_key(
                m.id,
                "gmail",
                "LOST@example.com",
                "Review",
                &approval(&[], None, true).summary
            )
        );
        // "Retry the unsent ones" may name it; it still does not go out.
        fake.lost.lock().unwrap().clear();
        let retry = send(&s, &m, approval(&["lost@example.com"], None, true))
            .await
            .unwrap();
        assert_eq!(retry["emails"][0]["error"], UNKNOWN);
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
        // Only the explicit "send again, may duplicate" goes out, with the same key.
        let mut confirmed = approval(&["lost@example.com"], None, true);
        confirmed.resend_unknown = true;
        let resent = send(&s, &m, confirmed).await.unwrap();
        assert!(resent["emails"][0]["sentAt"].is_i64());
        assert_eq!(resent["emails"][0]["key"], key.as_str());
        assert_eq!(fake.calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn slack_posts_only_to_my_dm_or_a_channel_i_am_confirmed_in() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        for refused in ["C0LEFT", "C0NOFLAG", "U0OTHER", "C0GONE"] {
            let out = send(&s, &m, approval(&[], Some(refused), true))
                .await
                .unwrap();
            assert_eq!(out["slack"]["to"], refused);
            assert_eq!(
                out["slack"]["error"],
                "This Slack destination is not allowed"
            );
            assert!(out["slack"]["startedAt"].is_null());
        }
        assert!(fake.calls.lock().unwrap().is_empty());
        let out = send(&s, &m, approval(&[], Some("C0TEAM"), true))
            .await
            .unwrap();
        assert!(out["slack"]["sentAt"].is_i64());
        assert_eq!(fake.calls.lock().unwrap()[0].1["channel"], "C0TEAM");

        // The picker lists only confirmed memberships.
        let listed = slack(State(s.clone())).await.unwrap().0;
        assert_eq!(listed["me"], "U0SELF");
        assert_eq!(listed["channels"], json!([{"id":"C0TEAM","name":"team"}]));
        // Settings refuse a channel the account is not in, and drop a stale saved one.
        let set = |c: &str| Settings {
            auto_send: true,
            recipients: Rule::Me,
            slack_channel: Some(c.into()),
        };
        assert!(
            set_settings(State(s.clone()), Json(set("C0LEFT")))
                .await
                .is_err()
        );
        assert!(
            set_settings(State(s.clone()), Json(set("C0TEAM")))
                .await
                .is_ok()
        );
        write(&settings_path(&s), &set("C0GONE")).unwrap();
        let other = complete(&s);
        let read = state(State(s.clone()), Path(other.id)).await.unwrap().0;
        assert!(read["slackChannel"].is_null());
        assert!(load_settings(&s).unwrap().slack_channel.is_none());
        write(&settings_path(&s), &set("C0TEAM")).unwrap();
        let read = state(State(s.clone()), Path(other.id)).await.unwrap().0;
        assert_eq!(read["slackChannel"], "C0TEAM");
        write(&settings_path(&s), &set("C0NOFLAG")).unwrap();
        let saved = get_settings(State(s.clone())).await.unwrap().0;
        assert!(saved["slackChannel"].is_null());
    }

    #[test]
    fn signed_in_owners_never_read_the_shared_connections_file() {
        let home = tempdir().unwrap();
        let shared = home.path().join(".arca/connections.json");
        fs::create_dir_all(shared.parent().unwrap()).unwrap();
        fs::write(
            &shared,
            r#"{"composioApiKey":"k","connectedAccounts":{"GMAIL":"ca_1"}}"#,
        )
        .unwrap();
        let at = |path: Option<PathBuf>| Composio {
            choices: Default::default(),
            path: std::sync::OnceLock::from(path),
            base: COMPOSIO.into(),
            http: reqwest::Client::new(),
        };
        let local = connections_path("local", Some(home.path().into()));
        assert_eq!(local.as_deref(), Some(shared.as_path()));
        assert!(at(local).connected("GMAIL"));
        // A signed-in account has no file on this Mac at all: it sends through Arca's server.
        let signed_in = connections_path("user-1", Some(home.path().into()));
        assert_eq!(signed_in, None);
        assert!(!at(signed_in).connected("GMAIL"));
        assert_eq!(connections_path("local", None), None);
        // Never bound: not connected.
        let unbound = Composio {
            choices: Default::default(),
            path: Default::default(),
            base: COMPOSIO.into(),
            http: reqwest::Client::new(),
        };
        assert!(!unbound.connected("GMAIL"));
    }

    /// What the stand-in server saw: operation, device sign-in header, body.
    type Calls = Arc<std::sync::Mutex<Vec<(String, Option<String>, Value, Option<String>)>>>;
    /// A stand-in for Arca's connector route that records what the daemon sent.
    async fn cloud_server(calls: Calls, active: Arc<std::sync::atomic::AtomicBool>) -> String {
        use axum::http::HeaderMap;
        use axum::routing::get;
        use std::sync::atomic::Ordering;
        let note = |calls: Calls| {
            move |path: &str, headers: &HeaderMap, body: Value| {
                let device = headers
                    .get("x-arca-device")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                let owner = headers
                    .get("x-arca-expected-owner")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                calls
                    .lock()
                    .unwrap()
                    .push((path.to_owned(), device, body, owner));
            }
        };
        let (n1, n2, n3, n4) = (
            note(calls.clone()),
            note(calls.clone()),
            note(calls.clone()),
            note(calls),
        );
        let app = Router::new()
            .route(
                "/connected_accounts",
                get(move |headers: HeaderMap| {
                    n1("connected_accounts", &headers, json!(null));
                    let on = active.load(Ordering::SeqCst);
                    async move {
                        Json(json!({"items":[
                            {"id":"ca_g","status":if on {"ACTIVE"} else {"INITIATED"},"toolkit":{"slug":"gmail"}},
                            {"id":"ca_s","status":"EXPIRED","toolkit":{"slug":"slack"}}]}))
                    }
                }),
            )
            .route(
                "/auth_configs",
                get(|| async { Json(json!({"items":[{"id":"ac_1"}]})) }),
            )
            .route(
                "/connected_accounts/link",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    n2("link", &headers, body);
                    async { Json(json!({"redirect_url":"https://connect.composio.dev/link/gmail","connected_account_id":"ca_new"})) }
                }),
            )
            .route(
                "/tools/execute/{slug}",
                post(move |Path(slug): Path<String>, headers: HeaderMap, Json(body): Json<Value>| {
                    n3(&format!("tool:{slug}"), &headers, body);
                    async { Json(json!({"successful":true,"data":{"id":"m1"}})) }
                }),
            )
            .route(
                "/files/upload/request",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    n4("upload", &headers, body);
                    async { Json(json!({"key":"k","new_presigned_url":"http://127.0.0.1:9/never"})) }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn a_signed_in_account_sends_and_connects_through_the_server_with_its_device_sign_in() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let calls = Arc::new(std::sync::Mutex::new(vec![]));
        let active = Arc::new(AtomicBool::new(true));
        let base = cloud_server(calls.clone(), active.clone()).await;
        let token = Arc::new(std::sync::Mutex::new(Some("d1.dev.sig".to_owned())));
        let t = token.clone();
        let cloud = Cloud::new(
            &base,
            "user-a",
            "fixture-profile",
            Box::new(move || t.lock().unwrap().clone()),
        );
        // Nothing is connected until the server has been asked; only ACTIVE accounts count.
        assert!(!cloud.connected("GMAIL"));
        cloud.refresh().await;
        assert!(cloud.connected("GMAIL"));
        assert!(!cloud.connected("SLACK"));
        let sent = cloud
            .tool(
                "GMAIL",
                "GMAIL_SEND_EMAIL",
                json!({"recipient_email":"a@b.co"}),
            )
            .await
            .unwrap();
        assert_eq!(sent["id"], "m1");
        assert!(
            cloud
                .tool("SLACK", "SLACK_SEND_MESSAGE", json!({}))
                .await
                .is_err()
        );
        {
            let calls = calls.lock().unwrap();
            let tool = calls
                .iter()
                .find(|c| c.0 == "tool:GMAIL_SEND_EMAIL")
                .unwrap();
            // The device sign-in and the account id only: no Composio user or key from this Mac.
            assert_eq!(tool.1.as_deref(), Some("d1.dev.sig"));
            assert_eq!(
                tool.2,
                json!({"connected_account_id":"ca_g","arguments":{"recipient_email":"a@b.co"}})
            );
        }
        // Connecting: the server's auth config and link, the page to open, a fresh read after.
        let url = cloud.connect("GMAIL").await.unwrap();
        assert_eq!(url, "https://connect.composio.dev/link/gmail");
        {
            let calls = calls.lock().unwrap();
            let link = calls.iter().find(|c| c.0 == "link").unwrap();
            assert_eq!(link.1.as_deref(), Some("d1.dev.sig"));
            assert_eq!(link.2, json!({"auth_config_id":"ac_1"}));
        }
        // Every call names the account the daemon belongs to, so a re-linked device is refused.
        for call in calls.lock().unwrap().iter() {
            assert_eq!(
                call.3.as_deref(),
                Some("user-a"),
                "{} lacks the owner",
                call.0
            );
        }
        active.store(false, Ordering::SeqCst);
        cloud.refresh().await;
        assert!(!cloud.connected("GMAIL"), "a pending link is not connected");
        // Signed out: nothing is connected and nothing is sent.
        *token.lock().unwrap() = None;
        cloud.refresh().await;
        let before = calls.lock().unwrap().len();
        assert!(cloud.connect("GMAIL").await.is_err());
        assert!(
            cloud
                .tool("GMAIL", "GMAIL_SEND_EMAIL", json!({}))
                .await
                .is_err()
        );
        assert_eq!(calls.lock().unwrap().len(), before);
    }

    #[tokio::test]
    async fn connecting_without_the_server_fails_so_the_card_can_open_settings() {
        let cloud = Cloud::new(
            "http://127.0.0.1:9",
            "user-a",
            "fixture-profile",
            Box::new(|| Some("d1.dev.sig".into())),
        );
        assert!(cloud.connect("GMAIL").await.is_err());
        cloud.refresh().await;
        assert!(!cloud.connected("GMAIL"));
        // The signed-out Mac user's file-based links cannot connect here at all.
        assert!(
            Composio {
                path: Default::default(),
                base: COMPOSIO.into(),
                http: reqwest::Client::new(),
                choices: Default::default(),
            }
            .connect("GMAIL")
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn composio_errors_are_short_and_say_whether_the_send_may_have_happened() {
        use axum::{http::StatusCode, routing::post};
        let app = Router::new().route(
            "/tools/execute/{slug}",
            post(|Path(slug): Path<String>| async move {
                let secret = "SECRET upstream detail with a token";
                match slug.as_str() {
                    "BAD" => (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error":{"message":secret}})),
                    ),
                    "DOWN" => (StatusCode::BAD_GATEWAY, Json(json!({"message":secret}))),
                    "NOPE" => (
                        StatusCode::OK,
                        Json(json!({"successful":false,"error":secret})),
                    ),
                    _ => (
                        StatusCode::OK,
                        Json(json!({"successful":true,"data":{"id":"m1"}})),
                    ),
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let dir = tempdir().unwrap();
        let path = dir.path().join("connections.json");
        fs::write(
            &path,
            r#"{"composioApiKey":"k","connectedAccounts":{"GMAIL":"ca_1"}}"#,
        )
        .unwrap();
        let c = Composio {
            path: std::sync::OnceLock::from(Some(path)),
            base: format!("http://{addr}"),
            http: reqwest::Client::new(),
            choices: Default::default(),
        };
        let bad = c.tool("GMAIL", "BAD", json!({})).await.err().unwrap();
        assert_eq!(bad.message, "Composio refused the request (HTTP 400)");
        assert!(!bad.maybe_sent);
        let down = c.tool("GMAIL", "DOWN", json!({})).await.err().unwrap();
        assert_eq!(down.message, "Composio refused the request (HTTP 502)");
        assert!(down.maybe_sent);
        let nope = c.tool("GMAIL", "NOPE", json!({})).await.err().unwrap();
        assert_eq!(nope.message, "GMAIL refused the message (HTTP 200)");
        assert!(!nope.maybe_sent);
        let missing = c.tool("SLACK", "OK", json!({})).await.err().unwrap();
        assert!(!missing.maybe_sent);
        assert_eq!(
            c.tool("GMAIL", "OK", json!({})).await.ok().unwrap()["id"],
            "m1"
        );
        // A refused connection never left the Mac.
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gone = closed.local_addr().unwrap();
        drop(closed);
        let c = Composio {
            base: format!("http://{gone}"),
            ..c
        };
        let refused = c.tool("GMAIL", "OK", json!({})).await.err().unwrap();
        assert!(!refused.maybe_sent);
    }

    #[test]
    fn notes_still_processing_cannot_be_approved() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let m = fixture(&s);
        s.save(&m).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(
            rt.block_on(send(&s, &m, approval(&["a@example.com"], None, true)))
                .is_err()
        );
    }

    #[tokio::test]
    async fn relayed_shared_at_from_another_device_blocks_a_mac_send() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        add_relay(
            &s,
            &m,
            json!({"sharedAt":"2026-12-04T01:02:03Z","sharedTo":"me@example.com"}),
        );
        assert!(
            send(&s, &m, approval(&["me@example.com"], None, true))
                .await
                .is_err()
        );
        assert!(fake.calls.lock().unwrap().is_empty());
        let read = state(State(s), Path(m.id)).await.unwrap().0;
        assert_eq!(read["elsewhere"]["sharedTo"], "me@example.com");
    }

    async fn shared_document(s: &MeetingsApp, id: Uuid) -> (String, Value) {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let state = State(s.clone());
        let name = id.to_string().to_uppercase();
        let list = sync::exchange(
            state.clone(),
            Json(json!({"shareAuthorityV1":true,"op":"list"})),
        )
        .await
        .unwrap()
        .0;
        let rev = list["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == json!(id))
            .unwrap()["rev"]
            .as_str()
            .unwrap()
            .to_owned();
        let response = sync::exchange(
            state,
            Json(json!({"shareAuthorityV1":true,"op":"get","uid":name,"rev":rev})),
        )
        .await
        .unwrap()
        .0;
        let wire =
            serde_json::from_slice(&STANDARD.decode(response["data"].as_str().unwrap()).unwrap())
                .unwrap();
        (rev, wire)
    }

    async fn put_document(s: &MeetingsApp, id: Uuid, base: Option<&str>, wire: Value) -> Value {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let bytes = serde_json::to_vec(&wire).unwrap();
        sync::exchange(
            State(s.clone()),
            Json(
                json!({"shareAuthorityV1":true,"op":"put","uid":id,"base":base,
            "size":bytes.len(),"data":STANDARD.encode(bytes),"upload":Uuid::new_v4()}),
            ),
        )
        .await
        .unwrap()
        .0
    }

    #[tokio::test]
    async fn local_send_without_replica_keeps_receipts_on_stale_edits_and_retry() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        fake.fail.lock().unwrap().push("bad@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let (old_rev, mut old_wire) = shared_document(&s, m.id).await;
        assert!(old_wire["sharedAt"].is_null());
        send(
            &s,
            &m,
            approval(&["me@example.com", "bad@example.com"], Some("U0SELF"), true),
        )
        .await
        .unwrap();
        assert!(s.get(m.id).unwrap().relay.is_none());
        let (rev, wire) = shared_document(&s, m.id).await;
        let claim = wire["sharedAt"].as_i64().unwrap();
        assert_eq!(wire["sharedTo"], "me@example.com");
        assert_eq!(wire["sharedSlackChannel"], "U0SELF");
        let ledger = WireLedger::read(&wire["sharedReceipts"]).unwrap();
        assert!(ledger.targets[0].state == TargetState::Sent);
        assert!(ledger.targets[1].state == TargetState::Failed);
        assert_eq!(ledger.targets[0].receipt.as_deref(), Some("msg-1"));
        old_wire["title"] = json!("Stale phone edit");
        assert_eq!(
            put_document(&s, m.id, Some(&old_rev), old_wire.clone()).await["conflict"],
            true
        );
        let ack = put_document(&s, m.id, Some(&rev), old_wire).await;
        let (rev, wire) = shared_document(&s, m.id).await;
        assert_eq!(
            ack["rev"], rev,
            "acknowledge the effective revision, not submitted bytes"
        );
        assert_eq!(wire["sharedAt"], claim);
        assert_eq!(wire["sharedTo"], "me@example.com");
        assert!(sync::locally_authored_for_sharing(
            &s,
            &s.get(m.id).unwrap()
        ));

        // The caller can lose the acknowledgment. A new process still reads share.json,
        // and an explicit retry addresses the known failure without repeating successes.
        let s = service_with(dir.path(), Share::new(fake.clone()));
        fake.fail.lock().unwrap().clear();
        let again = send(
            &s,
            &m,
            approval(&["me@example.com", "bad@example.com"], Some("U0SELF"), true),
        )
        .await
        .unwrap();
        assert!(again["emails"][1]["sentAt"].is_i64());
        assert_eq!(fake.calls.lock().unwrap().len(), 4);
        let (_, wire) = shared_document(&s, m.id).await;
        assert_eq!(wire["sharedAt"], claim);
        assert_eq!(wire["sharedTo"], "me@example.com, bad@example.com");
    }

    #[tokio::test]
    async fn imported_phone_meeting_defers_before_and_after_its_phone_claim() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../../../mobile/Packages/ArcaVoiceKit/Tests/ArcaVoiceKitTests/Fixtures/NotesShare/share-wire.json")).unwrap();
        let id = Uuid::parse_str(fixture["numeric"]["uid"].as_str().unwrap()).unwrap();
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let new = put_document(&s, id, None, fixture["omitted"].clone()).await;
        let m = s.get(id).unwrap();
        assert!(!sync::locally_authored_for_sharing(&s, &m));
        assert_eq!(
            state(State(s.clone()), Path(id)).await.unwrap().0["elsewhere"]["status"],
            "remote"
        );
        assert!(
            send(&s, &m, approval(&["sent@example.com"], None, true))
                .await
                .is_err()
        );
        let next = put_document(&s, id, new["rev"].as_str(), fixture["numeric"].clone()).await;
        assert_eq!(
            state(State(s.clone()), Path(id)).await.unwrap().0["elsewhere"]["status"],
            "partial"
        );
        let legacy = put_document(&s, id, next["rev"].as_str(), fixture["legacyISO"].clone()).await;
        let (rev, wire) = shared_document(&s, id).await;
        assert_eq!(legacy["rev"], rev);
        assert_eq!(wire["sharedAt"], fixture["numeric"]["sharedAt"]);
        assert_eq!(wire["sharedTo"], "sent@example.com");
        assert!(
            send(&s, &m, approval(&["sent@example.com"], None, true))
                .await
                .is_err()
        );
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn legacy_replica_with_locally_generated_notes_is_not_a_recording_origin() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        assert!(m.provider.is_some());
        add_relay(&s, &m, json!({}));
        assert!(
            send(&s, &m, approval(&["me@example.com"], None, true))
                .await
                .is_err()
        );
        assert!(fake.calls.lock().unwrap().is_empty());
        // A native file proves the origin, not that an old copy can no longer send.
        fs::write(s.folder(m.id).join("import.wav"), b"synthetic import").unwrap();
        let legacy = s.get(m.id).unwrap();
        s.refresh_index(&legacy).unwrap();
        assert!(
            send(&s, &m, approval(&["me@example.com"], None, true))
                .await
                .is_err()
        );
        assert!(fake.calls.lock().unwrap().is_empty());
        let (rev, wire) = shared_document(&s, m.id).await;
        assert_eq!(wire["confirmAuthorityV1"], true);
        assert!(put_document(&s, m.id, Some(&rev), wire).await["rev"].is_string());
        send(&s, &m, approval(&["me@example.com"], None, true))
            .await
            .unwrap();
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn waiting_approval_rereads_unknown_share_marker_under_lock() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let lock = s.share.lock.lock().await;
        let waiting = tokio::spawn({
            let s = s.clone();
            let id = m.id;
            async move {
                approve(
                    State(s),
                    Path(id),
                    Json(approval(&["me@example.com"], None, true)),
                )
                .await
            }
        });
        tokio::task::yield_now().await;
        add_relay(&s, &m, json!({"sharedAt":{"future":"claim"}}));
        drop(lock);
        assert!(waiting.await.unwrap().is_err());
        assert!(fake.calls.lock().unwrap().is_empty());
        assert_eq!(
            state(State(s), Path(m.id)).await.unwrap().0["elsewhere"]["status"],
            "uncertain"
        );
    }

    fn pdf(name: &str, body: &[u8]) -> AttachmentInput {
        use base64::{Engine, engine::general_purpose::STANDARD};
        AttachmentInput {
            name: name.into(),
            data: STANDARD.encode(body),
        }
    }

    #[tokio::test]
    async fn the_meeting_pdf_is_uploaded_once_and_attached_to_every_email_but_not_slack() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let mut a = approval(
            &["one@example.com", "two@example.com"],
            Some("U0SELF"),
            true,
        );
        a.attachment = Some(pdf("Review / notes", b"%PDF-1.7 synthetic"));
        let shared = send(&s, &m, a).await.unwrap();
        assert_eq!(
            *fake.uploads.lock().unwrap(),
            vec![("GMAIL".to_owned(), "GMAIL_SEND_EMAIL".to_owned(), 18)]
        );
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.len(), 3);
        for (slug, args) in calls.iter().take(2) {
            assert_eq!(slug, "GMAIL_SEND_EMAIL");
            assert_eq!(
                args["attachment"],
                json!({"name":"Review notes.pdf","mimetype":"application/pdf","s3key":"fixture/key"})
            );
        }
        assert_eq!(calls[2].0, "SLACK_SEND_MESSAGE");
        assert!(calls[2].1.get("attachment").is_none());
        assert_eq!(shared["attachment"]["bytes"], 18);
        let stored = fs::read_to_string(s.folder(m.id).join("share.json")).unwrap();
        assert!(
            !stored.contains("synthetic") && !stored.contains("JVBER"),
            "no PDF bytes on disk"
        );
    }

    #[tokio::test]
    async fn a_bad_attachment_is_refused_and_a_failed_upload_holds_only_the_emails() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        let mut a = approval(&["one@example.com"], None, true);
        a.attachment = Some(pdf("x", b"<html>not a pdf</html>"));
        assert!(send(&s, &m, a).await.is_err());
        assert!(fake.calls.lock().unwrap().is_empty());
        fake.refuse_upload
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut a = approval(&["one@example.com"], Some("U0SELF"), true);
        a.attachment = Some(pdf("Review", b"%PDF-1.7 synthetic"));
        let shared = send(&s, &m, a).await.unwrap();
        assert_eq!(
            shared["emails"][0]["error"],
            "could not upload the attachment"
        );
        assert!(shared["emails"][0]["startedAt"].is_null());
        assert!(shared["slack"]["sentAt"].is_i64());
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "SLACK_SEND_MESSAGE");
    }
}
