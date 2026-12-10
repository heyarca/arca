//! Approve-and-send for finished meeting notes. Port of the Swift app's
//! ComposioEmailSender + FinalPassRunner dedupe: every delivery is recorded in
//! the meeting's `share.json`, and nothing leaves without a POST from the
//! user's approval click.
use super::*;
use async_trait::async_trait;
use axum::extract::Extension;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

const COMPOSIO: &str = "https://backend.composio.dev/api/v3";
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
}
impl ToolError {
    fn not_sent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            maybe_sent: false,
        }
    }
}

/// The outside world: Composio tools and the local calendar. Tests swap it.
#[async_trait]
pub(super) trait Connections: Send + Sync {
    /// Called with the daemon's owner and profile before any other method.
    fn bind(&self, _owner: &str, _state: &FsPath) {}
    fn connected(&self, toolkit: &str) -> bool;
    async fn tool(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
    ) -> std::result::Result<Value, ToolError>;
    /// Uploads a file for one tool's file argument; the returned value goes in that argument.
    async fn upload(
        &self,
        _toolkit: &str,
        _slug: &str,
        _file: &Attachment,
    ) -> std::result::Result<Value, ToolError> {
        Err(ToolError::not_sent("attachments are not supported"))
    }
    async fn calendar(&self) -> Vec<arca_connectors::Item>;
    /// The Gmail address behind the connections file at `file`, which is how this Mac's links are
    /// proven to belong to one person. None when it cannot be told.
    async fn gmail_address_at(&self, _file: &FsPath) -> Option<String> {
        None
    }
    /// Starts connecting `toolkit` for this owner: the page to open. The new link stays pending
    /// in the owner's own connections until `settle` sees it active.
    async fn connect(
        &self,
        _toolkit: &str,
        _owner: &str,
        _mac_file: Option<&FsPath>,
    ) -> std::result::Result<String, ToolError> {
        Err(ToolError::not_sent("connecting is not available"))
    }
    /// Takes the pending links that became active into the owner's connections.
    async fn settle(&self) {}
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

pub(super) struct Share {
    tools: Arc<dyn Connections>,
    pub(super) lock: Mutex<()>,
    /// Serializes writes to the account's own connections file (adopt, connect, settle).
    profile: Mutex<()>,
    owner: std::sync::Mutex<Option<String>>,
    /// The signed-in account's email. This Mac's connections are only ever taken by the account
    /// whose email is the one on this Mac's Gmail.
    email: Option<String>,
    /// The Mac user's home, where `.arca/connections.json` lives.
    home: Option<PathBuf>,
}
impl Share {
    pub(super) fn new(tools: Arc<dyn Connections>) -> Self {
        Self {
            tools,
            lock: Mutex::new(()),
            profile: Mutex::new(()),
            owner: Default::default(),
            email: None,
            home: std::env::home_dir(),
        }
    }
    pub(super) fn with_email(mut self, email: Option<String>) -> Self {
        self.email = email.filter(|e| valid_email(e));
        self
    }
    #[cfg(test)]
    pub(super) fn with_home(mut self, home: &FsPath) -> Self {
        self.home = Some(home.to_owned());
        self
    }
    pub(super) fn composio() -> Self {
        Self::new(Arc::new(Composio {
            path: Default::default(),
            base: COMPOSIO.into(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .build()
                .unwrap_or_default(),
        }))
    }
    /// The tools, bound to this daemon's owner and profile.
    fn tools(&self, s: &Meetings) -> &dyn Connections {
        self.tools.bind(&s.chat.owner, &s.chat.state);
        &*self.tools
    }
    /// The Gmail account's own address; cached once known.
    pub(super) async fn owner(&self, s: &Meetings) -> Option<String> {
        let cached = self.owner.lock().ok().and_then(|o| o.clone());
        if cached.is_some() {
            return cached;
        }
        let tools = self.tools(s);
        if !tools.connected("GMAIL") {
            return None;
        }
        let data = tools
            .tool("GMAIL", "GMAIL_GET_PROFILE", json!({}))
            .await
            .ok()?;
        let profile = data.get("response_data").unwrap_or(&data);
        let email = profile["emailAddress"]
            .as_str()
            .filter(|e| valid_email(e))?;
        *self.owner.lock().ok()? = Some(email.to_owned());
        Some(email.to_owned())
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
}
/// Where the owner's Composio links live. The daemon is per account: the
/// signed-out daemon ("local") is this Mac's own user, whose links the Swift
/// app keeps in ~/.arca/connections.json. A signed-in owner reads only
/// `meetings/connections.json` in its own profile, next to share-settings.json and
/// where "Use this Mac's connections" (adopt) writes it, and never falls back to
/// the shared file, so one account can never send through another's Gmail or Slack.
fn connections_path(owner: &str, state: &FsPath, home: Option<PathBuf>) -> Option<PathBuf> {
    if owner == "local" {
        home.filter(|h| h.is_absolute())
            .map(|h| h.join(".arca/connections.json"))
    } else {
        Some(account_connections(state))
    }
}

/// A signed-in account's own links: read by the share card and written by adopt, one path for both.
fn account_connections(state: &FsPath) -> PathBuf {
    state.join("meetings").join("connections.json")
}

fn home_connections(home: Option<PathBuf>) -> Option<PathBuf> {
    home.filter(|h| h.is_absolute())
        .map(|h| h.join(".arca/connections.json"))
}

/// The toolkits meeting sharing uses. Nothing else on this Mac (Drive, Calendar) is ever taken.
const SHARE_TOOLKITS: [&str; 2] = ["GMAIL", "SLACK"];

fn read_json(path: &FsPath) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}
fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|v| !v.is_empty())
}
/// Replaces `path` atomically, readable by this user only.
fn write_private(path: &FsPath, value: &Value) -> Result<()> {
    let temp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    fs::write(
        &temp,
        serde_json::to_vec(value).map_err(|_| Failure("could not serialize connections"))?,
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&temp, path)?;
    Ok(())
}

/// The Gmail/Slack links on this Mac that the signed-in account may take, or None. A link is
/// only offered when this Mac's Gmail is provably the account's own (its address is the signed-in
/// email), so another account on the same Mac can never send as the first one. An account that
/// already took some links keeps the same Composio user, so only what it lacks is offered.
async fn adoptable(s: &Meetings) -> Option<Vec<String>> {
    if s.chat.owner == "local" {
        return None;
    }
    let me = s.share.email.as_deref()?;
    let file = home_connections(s.share.home.clone())?;
    let mac = read_json(&file)?;
    text(&mac["composioApiKey"])?;
    let user = text(&mac["userId"])?;
    let accounts = mac["connectedAccounts"].as_object()?;
    let mine = read_json(&account_connections(&s.chat.state));
    // The account's own links under another Composio user are a separate identity: nothing to merge.
    let same_user = match &mine {
        Some(m) => {
            if text(&m["userId"]) != Some(user) {
                return None;
            }
            true
        }
        None => false,
    };
    let toolkits: Vec<String> = SHARE_TOOLKITS
        .iter()
        .filter(|name| {
            accounts.get(**name).and_then(text).is_some()
                && mine
                    .as_ref()
                    .is_none_or(|m| text(&m["connectedAccounts"][**name]).is_none())
        })
        .map(|name| (*name).to_owned())
        .collect();
    if toolkits.is_empty() {
        return None;
    }
    if !same_user {
        let address = s.share.tools(s).gmail_address_at(&file).await?;
        if !address.eq_ignore_ascii_case(me) {
            return None;
        }
    }
    Some(toolkits)
}

/// Copies the provable Gmail/Slack links into the account's own connections, merging with what
/// it already has.
async fn adopt_connections(s: &Meetings) -> Result<Vec<String>> {
    let _guard = s.share.profile.lock().await;
    let toolkits = adoptable(s)
        .await
        .ok_or(Failure("this Mac's connections are not available to this account"))?;
    let file = home_connections(s.share.home.clone())
        .ok_or(Failure("home connections are unavailable"))?;
    let mac = read_json(&file).ok_or(Failure("home connections are invalid"))?;
    let target = account_connections(&s.chat.state);
    let mut merged = read_json(&target)
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    merged["composioApiKey"] = mac["composioApiKey"].clone();
    merged["userId"] = mac["userId"].clone();
    for name in &toolkits {
        merged["connectedAccounts"][name] = mac["connectedAccounts"][name].clone();
        if let Some(config) = text(&mac["authConfigs"][name]) {
            merged["authConfigs"][name] = config.into();
        }
        if let Some(pending) = merged["pending"].as_object_mut() {
            pending.remove(name);
        }
    }
    write_private(&target, &merged)?;
    Ok(toolkits)
}
impl Composio {
    async fn api(
        &self,
        key: &str,
        request: reqwest::RequestBuilder,
    ) -> std::result::Result<Value, ToolError> {
        let failed = || ToolError::not_sent("could not reach Composio");
        let response = request
            .header("x-api-key", key)
            .send()
            .await
            .map_err(|_| failed())?;
        if !response.status().is_success() {
            return Err(failed());
        }
        response.json().await.map_err(|_| failed())
    }
    /// Read on every call so connecting a toolkit later needs no restart.
    fn config(&self) -> Option<Config> {
        let path = self.path.get()?.as_ref()?;
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }
}
#[async_trait]
impl Connections for Composio {
    fn bind(&self, owner: &str, state: &FsPath) {
        self.path
            .get_or_init(|| connections_path(owner, state, std::env::home_dir()));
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
        let response = self
            .http
            .post(format!("{}/tools/execute/{slug}", self.base))
            .header("x-api-key", key)
            .json(&json!({"user_id":config.user_id.unwrap_or_default(),"connected_account_id":account,"arguments":args}))
            .send()
            .await
            .map_err(|e| ToolError {
                // Only a refused connection proves the request never left.
                maybe_sent: !e.is_connect(),
                message: "could not reach Composio".into(),
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(ToolError {
                maybe_sent: status.is_server_error(),
                message: format!("Composio refused the request (HTTP {})", status.as_u16()),
            });
        }
        let body: Value = response.json().await.unwrap_or(Value::Null);
        if body["successful"] == false {
            return Err(ToolError::not_sent(format!(
                "{toolkit} refused the message (HTTP {})",
                status.as_u16()
            )));
        }
        let mut data = body["data"].clone();
        if let (Some(fields), Some(log)) = (data.as_object_mut(), body["log_id"].as_str()) {
            fields.insert("log_id".into(), log.into());
        }
        Ok(data)
    }
    /// Composio's presigned upload (the flow the Swift app verified): ask for an upload URL with
    /// the file's md5, PUT the bytes there, then pass `{name, mimetype, s3key}` to the tool.
    async fn upload(
        &self,
        toolkit: &str,
        slug: &str,
        file: &Attachment,
    ) -> std::result::Result<Value, ToolError> {
        use md5::{Digest as _, Md5};
        let config = self
            .config()
            .ok_or_else(|| ToolError::not_sent("Composio is not set up"))?;
        let key = config
            .composio_api_key
            .filter(|k| !k.is_empty())
            .ok_or_else(|| ToolError::not_sent("Composio is not set up"))?;
        let md5 = Md5::digest(&file.bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let failed = || ToolError::not_sent("could not upload the attachment");
        let response = self
            .http
            .post(format!("{}/files/upload/request", self.base))
            .header("x-api-key", key)
            .json(&json!({"toolkit_slug":toolkit.to_lowercase(),"tool_slug":slug,"filename":file.name,"mimetype":file.mimetype,"md5":md5}))
            .send()
            .await
            .map_err(|_| failed())?;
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
        let put = self
            .http
            .put(url)
            .header("content-type", file.mimetype)
            .body(file.bytes.clone())
            .send()
            .await
            .map_err(|_| failed())?;
        if !put.status().is_success() {
            return Err(failed());
        }
        Ok(json!({"name":file.name,"mimetype":file.mimetype,"s3key":s3key}))
    }
    async fn gmail_address_at(&self, file: &FsPath) -> Option<String> {
        let at = Composio {
            path: std::sync::OnceLock::from(Some(file.to_owned())),
            base: self.base.clone(),
            http: self.http.clone(),
        };
        let data = at.tool("GMAIL", "GMAIL_GET_PROFILE", json!({})).await.ok()?;
        let profile = data.get("response_data").unwrap_or(&data);
        profile["emailAddress"]
            .as_str()
            .filter(|e| valid_email(e))
            .map(str::to_owned)
    }
    /// Initiate, for this owner's own Composio user: find or create the toolkit's auth config,
    /// ask for the OAuth link, and keep the new account id pending in the owner's connections.
    /// The API key may come from this Mac's file (it is the app's, not a person's login); the
    /// Composio user is always the owner's own, so no one else's Gmail or Slack is involved.
    async fn connect(
        &self,
        toolkit: &str,
        owner: &str,
        mac_file: Option<&FsPath>,
    ) -> std::result::Result<String, ToolError> {
        let failed = |m: &str| ToolError::not_sent(m.to_owned());
        if !SHARE_TOOLKITS.contains(&toolkit) {
            return Err(failed("unsupported toolkit"));
        }
        let path = self
            .path
            .get()
            .cloned()
            .flatten()
            .ok_or_else(|| failed("Composio is not set up"))?;
        let mut file = read_json(&path)
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        let key = text(&file["composioApiKey"])
            .map(str::to_owned)
            .or_else(|| {
                let mac = read_json(mac_file?)?;
                text(&mac["composioApiKey"]).map(str::to_owned)
            })
            .ok_or_else(|| failed("Composio is not set up"))?;
        let user = text(&file["userId"]).map(str::to_owned).unwrap_or_else(|| {
            format!("arca-{}", &format!("{:x}", Sha256::digest(owner.as_bytes()))[..16])
        });
        let slug = toolkit.to_lowercase();
        let auth = match text(&file["authConfigs"][toolkit]) {
            Some(id) => id.to_owned(),
            None => {
                let list = self
                    .api(
                        &key,
                        self.http.get(format!(
                            "{}/auth_configs?toolkit_slug={slug}",
                            self.base
                        )),
                    )
                    .await?;
                match list["items"].get(0).and_then(|i| text(&i["id"])) {
                    Some(id) => id.to_owned(),
                    None => {
                        let made = self
                            .api(
                                &key,
                                self.http.post(format!("{}/auth_configs", self.base)).json(
                                    &json!({"toolkit":{"slug":slug},"auth_config":{"type":"use_composio_managed_auth"}}),
                                ),
                            )
                            .await?;
                        text(&made["auth_config"]["id"])
                            .or_else(|| text(&made["id"]))
                            .ok_or_else(|| failed("could not set up the connection"))?
                            .to_owned()
                    }
                }
            }
        };
        let link = self
            .api(
                &key,
                self.http
                    .post(format!("{}/connected_accounts/link", self.base))
                    .json(&json!({"auth_config_id":auth,"user_id":user})),
            )
            .await?;
        let (Some(url), Some(id)) = (
            text(&link["redirect_url"]).filter(|u| u.starts_with("https://")),
            text(&link["connected_account_id"]),
        ) else {
            return Err(failed("could not start the connection"));
        };
        file["composioApiKey"] = key.into();
        file["userId"] = user.into();
        file["authConfigs"][toolkit] = auth.into();
        file["pending"][toolkit] = id.into();
        if !file["connectedAccounts"].is_object() {
            file["connectedAccounts"] = json!({});
        }
        write_private(&path, &file).map_err(|_| failed("could not save the connection"))?;
        Ok(url.to_owned())
    }
    async fn settle(&self) {
        let Some(path) = self.path.get().cloned().flatten() else {
            return;
        };
        let Some(mut file) = read_json(&path) else {
            return;
        };
        let (Some(key), Some(pending)) = (
            text(&file["composioApiKey"]).map(str::to_owned),
            file["pending"].as_object().cloned(),
        ) else {
            return;
        };
        let user = text(&file["userId"]).map(str::to_owned);
        let mut changed = false;
        for (toolkit, id) in pending {
            let Some(id) = id.as_str() else { continue };
            let Ok(account) = self
                .api(
                    &key,
                    self.http
                        .get(format!("{}/connected_accounts/{id}", self.base)),
                )
                .await
            else {
                continue;
            };
            let status = account["status"].as_str().unwrap_or_default();
            let ours = account["user_id"]
                .as_str()
                .is_none_or(|u| Some(u) == user.as_deref());
            if status.eq_ignore_ascii_case("ACTIVE") && ours {
                file["connectedAccounts"][&toolkit] = id.into();
            } else if !["INITIATED", "INITIALIZING"]
                .iter()
                .any(|waiting| status.eq_ignore_ascii_case(waiting))
            {
                // Failed, expired or someone else's: stop waiting on it.
            } else {
                continue;
            }
            file["pending"].as_object_mut().map(|p| p.remove(&toolkit));
            changed = true;
        }
        if changed {
            let _ = write_private(&path, &file);
        }
    }
    /// The Mac's calendar first. When it gives nothing (no Calendar permission, or the Google
    /// account isn't added to macOS Calendar), the connected Google Calendar over Composio.
    async fn calendar(&self) -> Vec<arca_connectors::Item> {
        let local = tokio::task::spawn_blocking(|| {
            arca_connectors::Calendar.for_meeting().unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        if !local.is_empty() || !self.connected("GOOGLECALENDAR") {
            return local;
        }
        let rfc = |ms: i64| {
            time::OffsetDateTime::from_unix_timestamp(ms / 1000)
                .ok()
                .and_then(|t| {
                    t.format(&time::format_description::well_known::Rfc3339)
                        .ok()
                })
        };
        let now = now();
        let (Some(from), Some(to)) = (rfc(now - 7 * 86_400_000), rfc(now + 86_400_000)) else {
            return local;
        };
        let args = json!({"calendarId":"primary","timeMin":from,"timeMax":to,"singleEvents":true,"maxResults":250});
        match self
            .tool("GOOGLECALENDAR", "GOOGLECALENDAR_EVENTS_LIST", args)
            .await
        {
            Ok(data) => google_events(&data),
            Err(_) => local,
        }
    }
}

/// Google Calendar `events.list` items in the shape the Mac calendar reader returns:
/// timed events only, attendees other than the calendar's owner, declined events skipped.
fn google_events(data: &Value) -> Vec<arca_connectors::Item> {
    let ms = |v: &Value| {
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
                reference: json!({"endAt": end,"recorder":recorder}),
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

/// Calendar attendees for a recording. Recordings are stamped when they stop,
/// so the meeting ran [end - duration, end]. Returns the emails to pre-select,
/// which is non-empty only when exactly one event overlaps and it starts and
/// ends within TOLERANCE of the recording. Otherwise the most-overlapping event
/// comes back as an unselected suggestion: (title, emails).
fn matching_events(
    items: &[arca_connectors::Item],
    end: i64,
    duration: i64,
) -> (
    Option<&arca_connectors::Item>,
    Option<&arca_connectors::Item>,
) {
    let start = end - duration.max(60_000);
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

fn attendees(
    items: &[arca_connectors::Item],
    end: i64,
    duration: i64,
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
    let (matched, suggestion) = matching_events(items, end, duration);
    (
        matched.map(emails).unwrap_or_default(),
        suggestion
            .map(|item| (item.body.chars().take(200).collect(), emails(item)))
            .filter(|(_, list)| !list.is_empty()),
    )
}

/// The calendar event this recording belongs to, for the notes prompt: its title and who was
/// invited, so the notes can name people instead of "an advisor". Only the event the share card
/// would pre-select, so a nearby meeting never lends its names.
pub(super) async fn invited(s: &Meetings, end: i64, duration: i64) -> Option<Value> {
    let items = s.share.tools(s).calendar().await;
    let (matched, _) = matching_events(&items, end, duration);
    let event = matched?;
    Some(
        json!({"title": event.body, "invited": event.participants, "recorder":event.reference.get("recorder")}),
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
    if !tools.connected("SLACK") {
        return Err(());
    }
    let me = match s.share.owner(s).await {
        Some(email) => tools
            .tool(
                "SLACK",
                "SLACK_FIND_USER_BY_EMAIL_ADDRESS",
                json!({"email":email}),
            )
            .await
            .ok()
            .and_then(|d| d["user"]["id"].as_str().map(str::to_owned))
            .filter(|id| valid_channel(id)),
        None => None,
    };
    let list = tools
        .tool(
            "SLACK",
            "SLACK_LIST_CONVERSATIONS",
            json!({"types":"public_channel,private_channel","exclude_archived":true,"limit":200}),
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

/// Takes links that finished connecting in the browser into the account's connections.
async fn settle(s: &Meetings) {
    let _guard = s.share.profile.lock().await;
    s.share.tools(s).settle().await;
}

pub(super) async fn get_settings(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    settle(&s).await;
    let mut value = serde_json::to_value(checked_settings(&s).await?.0)
        .map_err(|_| Failure("could not serialize sharing settings"))?;
    if let Some(toolkits) = adoptable(&s).await {
        value["adoptableConnections"] = json!(toolkits);
    }
    Ok(Json(value))
}

pub(super) async fn adopt(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    if phone.is_some() {
        return Err(Failure(
            "meeting sharing adoption is available on this Mac only",
        ));
    }
    let toolkits = adopt_connections(&s).await?;
    Ok(Json(
        json!({"adopted": true, "connectedToolkits": toolkits}),
    ))
}

#[derive(Deserialize)]
pub(super) struct ConnectBody {
    toolkit: String,
}
/// Starts connecting Gmail or Slack for this account: the page to open in the browser. The card
/// picks the new link up on its next read.
pub(super) async fn connect(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Json(body): Json<ConnectBody>,
) -> Result<Json<Value>> {
    if phone.is_some() {
        return Err(Failure("connecting is available on this Mac only"));
    }
    let toolkit = body.toolkit.to_ascii_uppercase();
    if !SHARE_TOOLKITS.contains(&toolkit.as_str()) {
        return Err(Failure("unsupported toolkit"));
    }
    let _guard = s.share.profile.lock().await;
    let mac = home_connections(s.share.home.clone());
    let url = s
        .share
        .tools(&s)
        .connect(&toolkit, &s.chat.owner, mac.as_deref())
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
    if !s.share.tools(&s).connected("SLACK") {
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
fn foreign_claim(m: &Meeting, shared: Option<&Shared>) -> Option<Value> {
    let remote = sync::shared_at(m)?;
    if shared.and_then(|sh| sh.claimed_at.as_deref()) == Some(remote) {
        return None;
    }
    Some(
        json!({"sharedAt": remote, "sharedTo": sync::wire(m).and_then(|w| w["sharedTo"].as_str())}),
    )
}

/// What the card needs: past deliveries, or default recipients for a new approval.
pub(super) async fn state(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    let m = s.get(id)?;
    let mut shared = load(&s, id)?;
    settle(&s).await;
    // Nothing is sending while the lock is free: a claim without a result was cut off.
    if let (Ok(_idle), Some(sh)) = (s.share.lock.try_lock(), shared.as_mut()) {
        for d in sh.emails.iter_mut().chain(sh.slack.as_mut()) {
            if d.in_flight() {
                d.error = Some(UNKNOWN.into());
            }
        }
    }
    let tools = s.share.tools(&s);
    let gmail = tools.connected("GMAIL");
    let slack = tools.connected("SLACK");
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
            let items = tools.calendar().await;
            let (matched, suggested) = attendees(&items, m.created_at, m.duration_ms as i64);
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
    Ok(Json(json!({
        "elsewhere": foreign_claim(&m, shared.as_ref()),
        "shared": shared,
        "recipients": normalized(recipients),
        "suggestion": suggestion,
        "slackChannel": channel,
        "autoSend": settings.auto_send,
        "gmail": gmail,
        "slack": slack,
        // This Mac's Gmail/Slack a signed-in account hasn't taken yet: the card offers them in place.
        "adoptable": if gmail || slack { None } else { adoptable(&s).await },
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Approval {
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
    let mut shared = load(&s, id)?.unwrap_or_default();
    // Another device already claimed this meeting: never send from here too.
    if foreign_claim(&m, Some(&shared)).is_some() {
        return Err(Failure("already shared from another device"));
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
            _ => {
                shared.slack = Some(Delivery::new(channel));
                queue.push(None);
            }
        }
    }
    let path = s.folder(id).join("share.json");
    write(&path, &shared)?;
    if !a.send || queue.is_empty() {
        return Ok(Json(json!(shared)));
    }
    // Claim the relay record while holding the same lock as share.json. This
    // closes the Mac/iPhone race before the first external request starts.
    let claimed_at = match shared.claimed_at.clone() {
        Some(claim) => claim,
        None => jiff::Timestamp::from_millisecond(now())
            .map_err(|_| Failure("could not timestamp meeting share"))?
            .to_string(),
    };
    shared.claimed_at = Some(claimed_at.clone());
    write(&path, &shared)?;
    sync::record_share(&s, id, &claimed_at, None, None, None)?;
    let body = html(&shared.subject, &shared.summary, m.created_at);
    let text = format!("**{}**\n\n{}", shared.subject, shared.summary);
    // The PDF is uploaded once for every email in this click. If that fails the emails are not
    // sent (they stay retryable); a Slack post still goes.
    let mut uploaded = None;
    let mut upload_failed = None;
    if let Some(file) = &attachment
        && queue.iter().any(Option::is_some)
    {
        match s
            .share
            .tools(&s)
            .upload("GMAIL", "GMAIL_SEND_EMAIL", file)
            .await
        {
            Ok(value) => {
                uploaded = Some(value);
                shared.attachment = Some(file.record());
            }
            Err(e) => upload_failed = Some(e.message),
        }
    }
    for target in queue {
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
        let delivery = match target {
            Some(i) => &mut shared.emails[i],
            None => shared
                .slack
                .as_mut()
                .ok_or(Failure("missing Slack delivery"))?,
        };
        if refused {
            delivery.started_at = None;
            delivery.error = Some("This Slack destination is not allowed".into());
            write(&path, &shared)?;
            continue;
        }
        if let (Some(_), Some(message)) = (target, &upload_failed) {
            delivery.started_at = None;
            delivery.error = Some(message.clone());
            write(&path, &shared)?;
            continue;
        }
        let kind = if target.is_some() { "gmail" } else { "slack" };
        // The pending claim, with its key, is on disk before Composio is called.
        delivery.key = Some(idempotency_key(id, kind, &delivery.to, &subject, &summary));
        delivery.started_at = Some(now());
        delivery.error = None;
        let to = delivery.to.clone();
        write(&path, &shared)?;
        let result = match target {
            Some(_) => {
                let mut args = json!({"recipient_email":to,"subject":shared.subject,"body":body,"is_html":true});
                if let Some(file) = &uploaded {
                    args["attachment"] = file.clone();
                }
                s.share
                    .tools(&s)
                    .tool("GMAIL", "GMAIL_SEND_EMAIL", args)
                    .await
            }
            None => {
                s.share
                    .tools(&s)
                    .tool(
                        "SLACK",
                        "SLACK_SEND_MESSAGE",
                        json!({"channel":to,"markdown_text":text}),
                    )
                    .await
            }
        };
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
            Err(e) if e.maybe_sent => delivery.error = Some(UNKNOWN.into()),
            Err(e) => delivery.error = Some(e.message),
        }
        write(&path, &shared)?;
    }
    let shared_to = shared
        .emails
        .iter()
        .filter(|d| d.sent_at.is_some())
        .map(|d| d.to.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let slack_channel = shared
        .slack
        .as_ref()
        .filter(|d| d.sent_at.is_some())
        .map(|d| d.to.as_str());
    let receipts = shared
        .emails
        .iter()
        .filter_map(|d| d.receipt.as_ref().map(|r| format!("gmail:{}={r}", d.to)))
        .chain(
            shared
                .slack
                .as_ref()
                .and_then(|d| d.receipt.as_ref().map(|r| format!("slack:{}={r}", d.to))),
        )
        .collect::<Vec<_>>()
        .join("; ");
    sync::record_share(
        &s,
        id,
        &claimed_at,
        (!shared_to.is_empty()).then_some(shared_to.as_str()),
        slack_channel,
        (!receipts.is_empty()).then_some(receipts.as_str()),
    )?;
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
    async fn calendar(&self) -> Vec<arca_connectors::Item> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, service_owned, service_with};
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
        /// The Gmail address behind this Mac's connections file.
        mac_email: Option<String>,
    }
    #[async_trait]
    impl Connections for Fake {
        fn connected(&self, _: &str) -> bool {
            true
        }
        async fn gmail_address_at(&self, _: &FsPath) -> Option<String> {
            self.mac_email.clone()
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
                });
            }
            Ok(json!({"id":format!("msg-{}", self.calls.lock().unwrap().len())}))
        }
        async fn upload(
            &self,
            toolkit: &str,
            slug: &str,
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
        async fn calendar(&self) -> Vec<arca_connectors::Item> {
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
    fn attendees_are_preselected_only_for_one_close_matching_event() {
        // Recording ran [1_500_000, 3_500_000].
        let (end, duration) = (3_500_000, 2_000_000);
        let close = event(1_000_000, 4_000_000, &["guest@example.com"]);
        let (picked, suggested) = attendees(&[close], end, duration);
        assert_eq!(picked, vec!["guest@example.com"]);
        assert!(suggested.is_none());
        // One overlapping event, but it runs an hour past the recording.
        let long = event(1_500_000, 7_200_000, &["late@example.com"]);
        let (picked, suggested) = attendees(&[long], end, duration);
        assert!(picked.is_empty());
        assert_eq!(
            suggested,
            Some(("Sync".into(), vec!["late@example.com".into()]))
        );
        // Two overlapping events: suggest the larger overlap, select nobody.
        let a = event(1_000_000, 4_000_000, &["a@example.com"]);
        let b = event(3_000_000, 6_000_000, &["b@example.com"]);
        let (picked, suggested) = attendees(&[b, a], end, duration);
        assert!(picked.is_empty());
        assert_eq!(suggested.unwrap().1, vec!["a@example.com".to_owned()]);
        // Nothing overlapping: nothing at all.
        let far = event(10_000_000, 11_000_000, &["far@example.com"]);
        assert_eq!(attendees(&[far], end, duration), (vec![], None));
    }

    #[test]
    fn a_call_that_starts_late_inside_its_booked_slot_still_fills_the_guest() {
        // 12/4: booked 23:30-24:00, the guest ran late, recorded 23:51-24:00 (9 minutes).
        let (slot, min) = (1_796_394_600_000_i64, 60_000);
        let booked = event(slot, slot + 30 * min, &["brian@heybaro.com"]);
        let (picked, suggested) = attendees(&[booked], slot + 30 * min + 21_267, 548_981);
        assert_eq!(picked, vec!["brian@heybaro.com"]);
        assert!(suggested.is_none());
        // A recording that runs well past its slot is another meeting: suggest only.
        let early = event(slot, slot + 30 * min, &["brian@heybaro.com"]);
        let (picked, _) = attendees(&[early], slot + 60 * min, 30 * min);
        assert!(picked.is_empty());
        // A short recording early in a long block is not that block's meeting.
        let block = event(slot, slot + 4 * 60 * min, &["team@example.com"]);
        let (picked, _) = attendees(&[block], slot + 60 * min, 30 * min);
        assert!(picked.is_empty());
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
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].at, 1_796_394_600_000);
        assert_eq!(items[0].reference["endAt"], 1_796_396_400_000_i64);
        assert_eq!(items[0].body, "Brian Cho <> 민성님");
        assert_eq!(
            items[0].participants,
            vec![json!({"name":"brian@heybaro.com","email":"brian@heybaro.com"})]
        );
        // Composio may wrap the list.
        assert_eq!(google_events(&json!({"response_data": data})).len(), 1);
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
        s.save(&m).unwrap();
        let named = invited(&s, m.created_at, m.duration_ms as i64)
            .await
            .unwrap();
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
        m.segments[0].text = "박민성입니다. 승호님 들어오셨네요. 준호가 말합니다.".into();
        m.notes = None;
        write(
            &s.dir.join("preferences.json"),
            &Preferences { disabled: true },
        )
        .unwrap();
        process_notes(&s, &mut m).await.unwrap();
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

    fn mac_file(home: &FsPath, body: Value) {
        let file = home.join(".arca/connections.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body.to_string()).unwrap();
    }
    fn full_mac() -> Value {
        json!({"composioApiKey":"k","userId":"arca-U1",
            "connectedAccounts":{"GMAIL":"ca_g","SLACK":"ca_s","GOOGLEDRIVE":"ca_d","GOOGLECALENDAR":"ca_c"},
            "authConfigs":{"GMAIL":"ac_g","SLACK":"ac_s","GOOGLEDRIVE":"ac_d"}})
    }
    fn signed_in(dir: &FsPath, home: &FsPath, mac_email: &str, me: &str) -> MeetingsApp {
        let fake = Fake {
            mac_email: Some(mac_email.into()),
            ..Default::default()
        };
        let share = Share::new(Arc::new(fake))
            .with_email(Some(me.into()))
            .with_home(home);
        service_owned(dir, share, "user-1")
    }

    #[tokio::test]
    async fn another_accounts_connections_on_this_mac_are_never_adoptable() {
        let (dir, home) = (tempdir().unwrap(), tempdir().unwrap());
        mac_file(home.path(), full_mac());
        // This Mac's Gmail is a@example.com; the signed-in account is b@example.com.
        let s = signed_in(dir.path(), home.path(), "a@example.com", "b@example.com");
        assert_eq!(adoptable(&s).await, None);
        assert!(adopt(State(s.clone()), None).await.is_err());
        assert!(!account_connections(&s.chat.state).exists());
        // An account whose email is unknown, and the signed-out Mac user, cannot adopt either.
        let share = Share::new(Arc::new(Fake {
            mac_email: Some("a@example.com".into()),
            ..Default::default()
        }))
        .with_home(home.path());
        let unknown = service_owned(dir.path(), share, "user-1");
        assert_eq!(adoptable(&unknown).await, None);
        assert!(adopt_connections(&unknown).await.is_err());
    }

    #[tokio::test]
    async fn the_account_that_owns_this_macs_gmail_adopts_only_gmail_and_slack() {
        let (dir, home) = (tempdir().unwrap(), tempdir().unwrap());
        mac_file(home.path(), full_mac());
        let s = signed_in(dir.path(), home.path(), "me@example.com", "Me@Example.com");
        assert_eq!(adoptable(&s).await, Some(vec!["GMAIL".into(), "SLACK".into()]));
        let got = adopt(State(s.clone()), None).await.unwrap().0;
        assert_eq!(got["connectedToolkits"], json!(["GMAIL", "SLACK"]));
        let mine = read_json(&account_connections(&s.chat.state)).unwrap();
        assert_eq!(mine["userId"], "arca-U1");
        assert_eq!(mine["connectedAccounts"], json!({"GMAIL":"ca_g","SLACK":"ca_s"}));
        assert_eq!(mine["authConfigs"], json!({"GMAIL":"ac_g","SLACK":"ac_s"}));
        assert_eq!(adoptable(&s).await, None);
    }

    #[tokio::test]
    async fn a_mac_with_only_calendar_or_drive_offers_nothing() {
        let (dir, home) = (tempdir().unwrap(), tempdir().unwrap());
        mac_file(
            home.path(),
            json!({"composioApiKey":"k","userId":"arca-U1",
                "connectedAccounts":{"GOOGLECALENDAR":"ca_c","GOOGLEDRIVE":"ca_d"}}),
        );
        let s = signed_in(dir.path(), home.path(), "me@example.com", "me@example.com");
        assert_eq!(adoptable(&s).await, None);
        assert!(adopt_connections(&s).await.is_err());
        assert!(!account_connections(&s.chat.state).exists());
    }

    #[tokio::test]
    async fn adopting_merges_into_the_accounts_existing_connections() {
        let (dir, home) = (tempdir().unwrap(), tempdir().unwrap());
        mac_file(home.path(), full_mac());
        let s = signed_in(dir.path(), home.path(), "nobody@example.com", "me@example.com");
        // The account already took Slack from this Mac's user earlier: only Gmail is left to take.
        let mine = account_connections(&s.chat.state);
        fs::write(
            &mine,
            json!({"composioApiKey":"k","userId":"arca-U1","connectedAccounts":{"SLACK":"ca_own"}})
                .to_string(),
        )
        .unwrap();
        assert_eq!(adoptable(&s).await, Some(vec!["GMAIL".into()]));
        adopt_connections(&s).await.unwrap();
        let merged = read_json(&mine).unwrap();
        assert_eq!(merged["connectedAccounts"], json!({"SLACK":"ca_own","GMAIL":"ca_g"}));
        // Connections under a different Composio user are a separate identity: never mixed.
        fs::write(
            &mine,
            json!({"composioApiKey":"k","userId":"arca-other","connectedAccounts":{}}).to_string(),
        )
        .unwrap();
        assert_eq!(adoptable(&s).await, None);
        assert!(adopt_connections(&s).await.is_err());
    }

    #[tokio::test]
    async fn connecting_gmail_starts_a_link_and_settles_it_once_active() {
        use axum::routing::get;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let reads = Arc::new(AtomicUsize::new(0));
        let seen = reads.clone();
        let app = Router::new()
            .route(
                "/auth_configs",
                get(|| async { Json(json!({"items":[]})) })
                    .post(|| async { Json(json!({"auth_config":{"id":"ac_new"}})) }),
            )
            .route(
                "/connected_accounts/link",
                post(|Json(body): Json<Value>| async move {
                    assert_eq!(body["auth_config_id"], "ac_new");
                    Json(json!({"redirect_url":"https://connect.example/gmail","connected_account_id":"ca_new"}))
                }),
            )
            .route(
                "/connected_accounts/{id}",
                get(move |Path(id): Path<String>| {
                    let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
                    async move {
                        assert_eq!(id, "ca_new");
                        Json(json!({"status": if first {"INITIATED"} else {"ACTIVE"}}))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let (dir, home) = (tempdir().unwrap(), tempdir().unwrap());
        mac_file(home.path(), full_mac());
        let mine = dir.path().join("connections.json");
        let c = Composio {
            path: std::sync::OnceLock::from(Some(mine.clone())),
            base: format!("http://{addr}"),
            http: reqwest::Client::new(),
        };
        let mac = home.path().join(".arca/connections.json");
        assert!(c.connect("DRIVE", "user-1", Some(&mac)).await.is_err());
        let url = c.connect("GMAIL", "user-1", Some(&mac)).await.unwrap();
        assert_eq!(url, "https://connect.example/gmail");
        let file = read_json(&mine).unwrap();
        // The app's key, but the account's own Composio user, and nothing connected yet.
        assert_eq!(file["composioApiKey"], "k");
        assert!(file["userId"].as_str().unwrap().starts_with("arca-"));
        assert_ne!(file["userId"], "arca-U1");
        assert_eq!(file["pending"]["GMAIL"], "ca_new");
        assert!(!c.connected("GMAIL"));
        c.settle().await;
        assert!(!c.connected("GMAIL"));
        c.settle().await;
        assert!(c.connected("GMAIL"));
        assert!(read_json(&mine).unwrap()["pending"].as_object().unwrap().is_empty());
    }

    #[test]
    fn signed_in_owners_never_read_the_shared_connections_file() {
        let home = tempdir().unwrap();
        let state = tempdir().unwrap();
        let shared = home.path().join(".arca/connections.json");
        fs::create_dir_all(shared.parent().unwrap()).unwrap();
        fs::write(
            &shared,
            r#"{"composioApiKey":"k","connectedAccounts":{"GMAIL":"ca_1"}}"#,
        )
        .unwrap();
        let at = |path: Option<PathBuf>| Composio {
            path: std::sync::OnceLock::from(path),
            base: COMPOSIO.into(),
            http: reqwest::Client::new(),
        };
        let local = connections_path("local", state.path(), Some(home.path().into()));
        assert_eq!(local.as_deref(), Some(shared.as_path()));
        assert!(at(local).connected("GMAIL"));
        let signed_in = connections_path("user-1", state.path(), Some(home.path().into()));
        assert_eq!(
            signed_in.as_deref(),
            Some(state.path().join("meetings/connections.json").as_path())
        );
        assert!(!at(signed_in).connected("GMAIL"));
        assert_eq!(connections_path("local", state.path(), None), None);
        // Never bound: not connected.
        let unbound = Composio {
            path: Default::default(),
            base: COMPOSIO.into(),
            http: reqwest::Client::new(),
        };
        assert!(!unbound.connected("GMAIL"));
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

    #[tokio::test]
    async fn local_send_emits_the_shared_wire_keys_and_its_own_claim_allows_a_retry() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        fake.fail.lock().unwrap().push("bad@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let m = complete(&s);
        add_relay(&s, &m, json!({}));
        let _ = send(
            &s,
            &m,
            approval(&["me@example.com", "bad@example.com"], Some("U0SELF"), true),
        )
        .await
        .unwrap();
        let saved: Meeting = read(&s.folder(m.id).join("meeting.json")).unwrap();
        let wire = sync::wire(&saved).unwrap();
        let claim = wire["sharedAt"].as_str().unwrap().to_owned();
        assert_eq!(wire["sharedTo"], "me@example.com");
        assert_eq!(wire["sharedSlackChannel"], "U0SELF");
        assert_eq!(
            wire["sharedReceipts"],
            "gmail:me@example.com=msg-1; slack:U0SELF=msg-3"
        );
        // This Mac's own claim does not block retrying the failed recipient.
        fake.fail.lock().unwrap().clear();
        let card = state(State(s.clone()), Path(m.id)).await.unwrap().0;
        assert!(card["elsewhere"].is_null());
        let again = send(&s, &m, approval(&["bad@example.com"], None, true))
            .await
            .unwrap();
        assert!(again["emails"][1]["sentAt"].is_i64());
        assert_eq!(fake.calls.lock().unwrap().len(), 4);
        let saved: Meeting = read(&s.folder(m.id).join("meeting.json")).unwrap();
        assert_eq!(sync::wire(&saved).unwrap()["sharedAt"], claim.as_str());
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
