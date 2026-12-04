//! Approve-and-send for finished meeting notes. Port of the Swift app's
//! ComposioEmailSender + FinalPassRunner dedupe: every delivery is recorded in
//! the meeting's `share.json`, and nothing leaves without a POST from the
//! user's approval click.
use super::*;
use async_trait::async_trait;
use std::collections::HashMap;

const COMPOSIO: &str = "https://backend.composio.dev/api/v3";
const MAX_RECIPIENTS: usize = 25;
const MAX_SUMMARY: usize = 200_000;
const INTERRUPTED: &str = "interrupted";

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
    fn new(to: String) -> Self {
        Self {
            to,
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
    subject: String,
    summary: String,
    emails: Vec<Delivery>,
    slack: Option<Delivery>,
}

/// The outside world: Composio tools and the local calendar. Tests swap it.
#[async_trait]
pub(super) trait Connections: Send + Sync {
    fn connected(&self, toolkit: &str) -> bool;
    async fn tool(
        &self,
        toolkit: &str,
        slug: &str,
        args: Value,
    ) -> std::result::Result<Value, String>;
    async fn calendar(&self) -> Vec<arca_connectors::Item>;
}

pub(super) struct Share {
    tools: Arc<dyn Connections>,
    lock: Mutex<()>,
    owner: std::sync::Mutex<Option<String>>,
}
impl Share {
    pub(super) fn new(tools: Arc<dyn Connections>) -> Self {
        Self {
            tools,
            lock: Mutex::new(()),
            owner: Default::default(),
        }
    }
    pub(super) fn composio() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self::new(Arc::new(Composio {
            path: home.join(".arca/connections.json"),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .build()
                .unwrap_or_default(),
        }))
    }
    /// The Gmail account's own address; cached once known.
    async fn owner(&self) -> Option<String> {
        let cached = self.owner.lock().ok().and_then(|o| o.clone());
        if cached.is_some() {
            return cached;
        }
        if !self.tools.connected("GMAIL") {
            return None;
        }
        let data = self
            .tools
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
    path: PathBuf,
    http: reqwest::Client,
}
impl Composio {
    /// Read on every call so connecting a toolkit later needs no restart.
    fn config(&self) -> Option<Config> {
        serde_json::from_slice(&fs::read(&self.path).ok()?).ok()
    }
}
#[async_trait]
impl Connections for Composio {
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
    ) -> std::result::Result<Value, String> {
        let config = self.config().ok_or("Composio is not set up")?;
        let key = config
            .composio_api_key
            .filter(|k| !k.is_empty())
            .ok_or("Composio is not set up")?;
        let account = config
            .connected_accounts
            .get(toolkit)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| format!("{toolkit} is not connected"))?;
        let response = self
            .http
            .post(format!("{COMPOSIO}/tools/execute/{slug}"))
            .header("x-api-key", key)
            .json(&json!({"user_id":config.user_id.unwrap_or_default(),"connected_account_id":account,"arguments":args}))
            .send()
            .await
            .map_err(|_| "could not reach Composio".to_owned())?;
        let status = response.status();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        let message = body["error"]["message"]
            .as_str()
            .or(body["error"].as_str())
            .or(body["message"].as_str())
            .map(|m| m.chars().take(300).collect::<String>());
        if !status.is_success() {
            return Err(message.unwrap_or_else(|| format!("HTTP {}", status.as_u16())));
        }
        if body["successful"] == false {
            return Err(message.unwrap_or_else(|| "tool error".into()));
        }
        let mut data = body["data"].clone();
        if let (Some(fields), Some(log)) = (data.as_object_mut(), body["log_id"].as_str()) {
            fields.insert("log_id".into(), log.into());
        }
        Ok(data)
    }
    async fn calendar(&self) -> Vec<arca_connectors::Item> {
        use arca_connectors::Source;
        tokio::task::spawn_blocking(|| arca_connectors::Calendar.read().unwrap_or_default())
            .await
            .unwrap_or_default()
    }
}

fn valid_email(raw: &str) -> bool {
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

/// Emails of the calendar event that overlaps the recording most.
/// Recordings are stamped when they stop, so the meeting ran [end - duration, end].
fn attendees(items: &[arca_connectors::Item], end: i64, duration: i64) -> Vec<String> {
    let start = end - duration.max(60_000);
    items
        .iter()
        .filter_map(|item| {
            let until = item.reference["endAt"].as_i64()?;
            let overlap = until.min(end) - item.at.max(start);
            // Twelve hours or more is an all-day block, not this meeting.
            (overlap > 0 && until - item.at < 12 * 3_600_000).then_some((overlap, item))
        })
        .max_by_key(|(overlap, _)| *overlap)
        .map(|(_, item)| {
            item.participants
                .iter()
                .filter_map(|p| p["email"].as_str())
                .filter(|e| valid_email(e))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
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

pub(super) async fn get_settings(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    Ok(Json(json!(load_settings(&s)?)))
}
pub(super) async fn set_settings(
    State(s): State<MeetingsApp>,
    Json(settings): Json<Settings>,
) -> Result<Json<Value>> {
    if settings
        .slack_channel
        .as_deref()
        .is_some_and(|c| !valid_channel(c))
    {
        return Err(Failure("invalid Slack channel"));
    }
    write(&settings_path(&s), &settings)?;
    Ok(Json(json!(settings)))
}

/// Slack destinations: the user's own DM and the channels they are in.
pub(super) async fn slack(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    let tools = &s.share.tools;
    if !tools.connected("SLACK") {
        return Ok(Json(json!({"connected":false,"me":null,"channels":[]})));
    }
    let me = match s.share.owner().await {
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
        .map_err(|_| Failure("could not read Slack channels"))?;
    let mut channels: Vec<Value> = list["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["is_member"] != false && c["is_archived"] != true)
        .filter_map(|c| {
            let id = c["id"].as_str().filter(|id| valid_channel(id))?;
            Some(json!({"id":id,"name":c["name"].as_str().unwrap_or(id)}))
        })
        .collect();
    channels.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(Json(json!({"connected":true,"me":me,"channels":channels})))
}

/// What the card needs: past deliveries, or default recipients for a new approval.
pub(super) async fn state(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    let m = s.get(id)?;
    let settings = load_settings(&s)?;
    let mut shared = load(&s, id)?;
    // Nothing is sending while the lock is free: a claim without a result was cut off.
    if let (Ok(_idle), Some(sh)) = (s.share.lock.try_lock(), shared.as_mut()) {
        for d in sh.emails.iter_mut().chain(sh.slack.as_mut()) {
            if d.started_at.is_some() && d.sent_at.is_none() && d.error.is_none() {
                d.error = Some(INTERRUPTED.into());
            }
        }
    }
    let gmail = s.share.tools.connected("GMAIL");
    let slack = s.share.tools.connected("SLACK");
    let mut recipients = vec![];
    if shared.is_none() && gmail {
        recipients.extend(s.share.owner().await);
        if settings.recipients == Rule::Attendees {
            let items = s.share.tools.calendar().await;
            recipients.extend(attendees(&items, m.created_at, m.duration_ms as i64));
        }
    }
    Ok(Json(json!({
        "shared": shared,
        "recipients": normalized(recipients),
        "slackChannel": settings.slack_channel.filter(|_| slack),
        "autoSend": settings.auto_send,
        "gmail": gmail,
        "slack": slack,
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
}

/// The approval click. Each address and channel goes out at most once:
/// a recorded `sentAt` is never sent again, whatever the caller asks.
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
    let _sending = s.share.lock.lock().await;
    if sync::shared_at(&m).is_some() {
        return Ok(Json(sync::share_state(&m)));
    }
    let mut shared = load(&s, id)?.unwrap_or_default();
    // Under the lock nothing is in flight: a claim without a result was cut off.
    for d in shared.emails.iter_mut().chain(shared.slack.as_mut()) {
        if d.started_at.is_some() && d.sent_at.is_none() && d.error.is_none() {
            d.error = Some(INTERRUPTED.into());
        }
    }
    let delivered = |d: &Delivery| d.sent_at.is_some();
    if !shared
        .emails
        .iter()
        .chain(shared.slack.as_ref())
        .any(delivered)
    {
        shared.subject = subject.into();
        shared.summary = a.summary;
    }
    shared.approved_at.get_or_insert_with(now);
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
        if !delivered(&shared.emails[index]) {
            queue.push(Some(index));
        }
    }
    if let Some(channel) = channel {
        match &shared.slack {
            Some(d) if delivered(d) => {}
            _ => {
                shared.slack = Some(Delivery::new(channel));
                queue.push(None);
            }
        }
    }
    let path = s.folder(id).join("share.json");
    write(&path, &shared)?;
    if !a.send {
        return Ok(Json(json!(shared)));
    }
    // Claim the relay record while holding the same lock as share.json. This
    // closes the Mac/iPhone race before the first external request starts.
    let claimed_at = jiff::Timestamp::from_millisecond(now())
        .map_err(|_| Failure("could not timestamp meeting share"))?
        .to_string();
    sync::record_share(&s, id, &claimed_at, None, None, None)?;
    let body = html(&shared.subject, &shared.summary, m.created_at);
    let text = format!("**{}**\n\n{}", shared.subject, shared.summary);
    for target in queue {
        let delivery = match target {
            Some(i) => &mut shared.emails[i],
            None => shared
                .slack
                .as_mut()
                .ok_or(Failure("missing Slack delivery"))?,
        };
        delivery.started_at = Some(now());
        delivery.error = None;
        let to = delivery.to.clone();
        write(&path, &shared)?;
        let result = match target {
            Some(_) => {
                s.share
                    .tools
                    .tool(
                        "GMAIL",
                        "GMAIL_SEND_EMAIL",
                        json!({"recipient_email":to,"subject":shared.subject,"body":body,"is_html":true}),
                    )
                    .await
            }
            None => {
                s.share
                    .tools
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
            Err(e) => delivery.error = Some(e),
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

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, service_with};
    use super::*;
    use tempfile::tempdir;

    #[derive(Default)]
    struct Fake {
        calls: std::sync::Mutex<Vec<(String, Value)>>,
        fail: std::sync::Mutex<Vec<String>>,
        events: Vec<arca_connectors::Item>,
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
        ) -> std::result::Result<Value, String> {
            if slug == "GMAIL_GET_PROFILE" {
                return Ok(json!({"response_data":{"emailAddress":"owner@example.com"}}));
            }
            self.calls.lock().unwrap().push((slug.into(), args.clone()));
            let to = args["recipient_email"]
                .as_str()
                .or(args["channel"].as_str());
            if to.is_some_and(|to| self.fail.lock().unwrap().iter().any(|f| f == to)) {
                return Err("synthetic rejection".into());
            }
            Ok(json!({"id":format!("msg-{}", self.calls.lock().unwrap().len())}))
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
        }
    }

    #[tokio::test]
    async fn approving_sends_each_recipient_once_and_retries_only_the_failed_one() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        fake.fail.lock().unwrap().push("bad@example.com".into());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let first = approve(
            State(s.clone()),
            Path(m.id),
            Json(approval(
                &["Owner@example.com", "owner@example.com ", "bad@example.com"],
                Some("U0SELF"),
                true,
            )),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(first["emails"][0]["sentAt"].is_i64(), true);
        assert_eq!(first["emails"][0]["receipt"], "msg-1");
        assert_eq!(first["emails"][1]["error"], "synthetic rejection");
        assert_eq!(first["slack"]["receipt"], "msg-3");
        assert_eq!(fake.calls.lock().unwrap().len(), 3);
        let body = fake.calls.lock().unwrap()[0].1["body"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(body.contains("<h3>Decisions</h3>") && body.contains("• We decided to ship."));
        // A retry (or a relaunch replaying the click) never resends delivered targets.
        fake.fail.lock().unwrap().clear();
        let again = approve(
            State(s.clone()),
            Path(m.id),
            Json(approval(
                &["owner@example.com", "bad@example.com"],
                Some("U0SELF"),
                true,
            )),
        )
        .await
        .unwrap()
        .0;
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[3].1["recipient_email"], "bad@example.com");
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
        let held = approve(
            State(s.clone()),
            Path(m.id),
            Json(approval(&["owner@example.com"], None, false)),
        )
        .await
        .unwrap()
        .0;
        assert!(held["approvedAt"].is_i64());
        assert!(held["emails"][0]["sentAt"].is_null());
        assert!(fake.calls.lock().unwrap().is_empty());
        for bad in [
            approval(&["x@example.com\r\nBcc: y@example.com"], None, true),
            approval(&[], Some("C1;rm"), true),
            approval(&[], None, true),
        ] {
            assert!(
                approve(State(s.clone()), Path(m.id), Json(bad))
                    .await
                    .is_err()
            );
        }
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_send_cut_off_mid_flight_is_shown_as_unconfirmed_not_resent_silently() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let mut cut = Delivery::new("owner@example.com".into());
        cut.started_at = Some(1);
        write(
            &s.folder(m.id).join("share.json"),
            &Shared {
                approved_at: Some(1),
                subject: "Review".into(),
                summary: "x".into(),
                emails: vec![cut],
                slack: None,
            },
        )
        .unwrap();
        // The unrelated new recipient goes out; the cut-off one waits for its own retry.
        let shared = approve(
            State(s.clone()),
            Path(m.id),
            Json(approval(&["new@example.com"], None, true)),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(shared["emails"][0]["error"], INTERRUPTED);
        assert!(shared["emails"][1]["sentAt"].is_i64());
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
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
            rt.block_on(approve(
                State(s.clone()),
                Path(m.id),
                Json(approval(&["a@example.com"], None, true))
            ))
            .is_err()
        );
    }

    #[tokio::test]
    async fn relayed_shared_at_blocks_a_mac_send() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let s = service_with(dir.path(), Share::new(fake.clone()));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let path = s.folder(m.id).join("meeting.json");
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["relay"] = json!({"wire":{"sharedAt":"2026-12-04T01:02:03Z","sharedTo":"me@example.com"},"projection":{}});
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let result = approve(
            State(s),
            Path(m.id),
            Json(approval(&["me@example.com"], None, true)),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(result["alreadySent"], true);
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn local_send_emits_the_shared_wire_keys() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), Share::new(Arc::new(Fake::default())));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let path = s.folder(m.id).join("meeting.json");
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["relay"] = json!({"wire":{},"projection":{}});
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let _ = approve(
            State(s.clone()),
            Path(m.id),
            Json(approval(&["me@example.com"], Some("U0SELF"), true)),
        )
        .await
        .unwrap();
        let saved: Meeting = read(&s.folder(m.id).join("meeting.json")).unwrap();
        let wire = sync::wire(&saved).unwrap();
        assert!(wire["sharedAt"].as_str().is_some());
        assert_eq!(wire["sharedTo"], "me@example.com");
        assert_eq!(wire["sharedSlackChannel"], "U0SELF");
        assert_eq!(
            wire["sharedReceipts"],
            "gmail:me@example.com=msg-1; slack:U0SELF=msg-2"
        );
    }
}
