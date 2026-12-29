//! "Is this app connected?", answered with one real read instead of the mere existence of a link:
//! Gmail's profile, the calendar list, the Slack workspace. The same answer feeds every card in
//! the window (chat, Settings, sharing), and the main chat's calendar lines.
use super::*;

/// The apps a person can connect here, as Composio names them.
pub(in crate::desktop_chat) const APPS: [&str; 3] = ["GMAIL", "GOOGLECALENDAR", "SLACK"];

#[derive(Deserialize)]
pub(in crate::desktop_chat) struct AppBody {
    toolkit: String,
    attempt: Option<String>,
    #[serde(default)]
    cancel: bool,
}

/// What a card shows. `state` is one of `notConnected`, `connected`, `attention` (a link exists
/// that no longer works) and `failed` (nothing could be read); `reason` says why when that helps.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(in crate::desktop_chat) struct Verdict {
    toolkit: String,
    pub(super) state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    /// The name the app reports for the account Arca reads. Only set after a read worked.
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    /// `mac` when the calendar read worked through this Mac's own Calendar, not Google.
    #[serde(skip_serializing_if = "Option::is_none")]
    via: Option<&'static str>,
    /// This Mac's Calendar access, for the calendar card: `fullAccess`, `notDetermined`, `denied`...
    #[serde(skip_serializing_if = "Option::is_none")]
    mac: Option<&'static str>,
    /// Other accounts of this app that are linked too and that Arca does not read.
    other_accounts: usize,
    /// Only a signed-in account connects (and disconnects) through Arca's server.
    can_connect: bool,
}

fn verdict(toolkit: &str, state: &'static str, reason: Option<&'static str>) -> Verdict {
    Verdict {
        toolkit: toolkit.into(),
        state,
        reason,
        account: None,
        via: None,
        mac: None,
        other_accounts: 0,
        can_connect: false,
    }
}

/// An account name that is safe to show: one line, no control characters, not absurdly long.
fn label(raw: &str) -> Option<String> {
    let text: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    (!text.is_empty()).then_some(text)
}

pub(super) fn proof(app: &str, data: &Value) -> std::result::Result<Option<String>, ToolError> {
    let data = data.get("response_data").unwrap_or(data);
    let name = match app {
        "GMAIL" => data["emailAddress"]
            .as_str()
            .or(data["email_address"].as_str())
            .filter(|s| valid_email(s))
            .map(str::to_owned),
        "GOOGLECALENDAR" if data["items"].is_array() => {
            return Ok(data["items"]
                .as_array()
                .and_then(|a| a.iter().find(|c| c["primary"] == true))
                .and_then(|c| c["id"].as_str().or(c["summary"].as_str()))
                .and_then(label));
        }
        "SLACK" if data["ok"] != false => data["team"]["name"]
            .as_str()
            .or(data["team"]["domain"].as_str())
            .and_then(label),
        _ => None,
    };
    name.map(Some)
        .ok_or_else(|| ToolError::not_sent("missing account proof").because(Cause::Refused))
}
fn failure(app: &str, cause: Cause) -> Verdict {
    match cause {
        Cause::SignedOut => verdict(app, "notConnected", Some("signedOut")),
        Cause::Unreached => verdict(app, "failed", Some("offline")),
        Cause::Refused => verdict(app, "attention", Some("refused")),
        _ => verdict(app, "failed", Some("unavailable")),
    }
}
async fn inspect(tools: &dyn Connections, app: &str, attempt: Option<&str>) -> Verdict {
    let attention = || verdict(app, "attention", Some("storage"));
    let Some(choices) = tools.choices() else {
        return verdict(app, "notConnected", None);
    };
    let Ok(before) = choices.choice(app) else {
        return attention();
    };
    if attempt.is_none() && before.as_ref().is_some_and(|c| c.id.is_none()) {
        return verdict(app, "notConnected", None);
    }
    let pending = match attempt {
        Some(client) => match choices.pending(app, client) {
            Ok(id) => Some(id),
            Err(_) => return verdict(app, "failed", Some("expired")),
        },
        None => None,
    };
    if let Err(e) = tools.reload().await {
        return failure(app, e);
    }
    if !choices.choice(app).is_ok_and(|after| {
        after.unwrap_or_default().generation == before.unwrap_or_default().generation
    }) {
        return verdict(app, "failed", Some("expired"));
    }
    let standing = tools.standing(app);
    let status = pending
        .as_ref()
        .map(|id| {
            standing
                .statuses
                .get(id)
                .map_or("INITIATED", String::as_str)
        })
        .or(standing.stalled.as_deref());
    let id = match pending.as_ref() {
        Some(id) if status == Some("ACTIVE") => Some(id),
        Some(_) => None,
        None if standing.active => standing.ids.first(),
        None => None,
    };
    let Some(id) = id else {
        return match status {
            None => verdict(app, "notConnected", None),
            Some("INITIATED" | "INITIALIZING") => verdict(app, "notConnected", Some("pending")),
            Some("FAILED") => verdict(app, "failed", Some("declined")),
            _ => verdict(app, "attention", Some("expired")),
        };
    };
    let Ok(lease) = choices.lease(app, id, attempt) else {
        return attention();
    };
    let slug = match app {
        "GMAIL" => "GMAIL_GET_PROFILE",
        "GOOGLECALENDAR" => "GOOGLECALENDAR_LIST_CALENDARS",
        _ => "SLACK_FETCH_TEAM_INFO",
    };
    let account = match tools
        .probe(app, slug, &lease)
        .await
        .and_then(|d| proof(app, &d))
    {
        Ok(name) => name,
        Err(e) => return failure(app, e.cause),
    };
    if choices.commit(&lease).is_err() {
        return attention();
    }
    Verdict {
        account,
        via: (app == "GOOGLECALENDAR").then_some("google"),
        other_accounts: standing.others,
        ..verdict(app, "connected", None)
    }
}
pub(super) async fn check(tools: &dyn Connections, signed_in: bool, app: &str) -> Verdict {
    let mut out = inspect(tools, app, None).await;
    out.can_connect = signed_in;
    out
}

fn known(toolkit: &str) -> Result<String> {
    let toolkit = toolkit.to_ascii_uppercase();
    if toolkit == MAC || APPS.contains(&toolkit.as_str()) {
        Ok(toolkit)
    } else {
        Err(Failure("unsupported toolkit"))
    }
}

fn this_mac_only(phone: &Option<Extension<super::super::super::idle::FromPhone>>) -> Result<()> {
    if phone.is_some() {
        return Err(Failure("connections are available on this Mac only"));
    }
    Ok(())
}

/// `POST /v3/connections/check`: where one app stands, proven by a read. This Mac only: the
/// answer names the account.
pub(in crate::desktop_chat) async fn check_route(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<AppBody>,
) -> Result<Json<Verdict>> {
    this_mac_only(&phone)?;
    let toolkit = known(&body.toolkit)?;
    let tools = s.share.tools(&s);
    let attempt = body.attempt.as_deref();
    if body.cancel {
        if let (Some(c), Some(id)) = (tools.choices(), attempt) {
            c.cancel(&toolkit, id);
        }
        return Ok(Json(verdict(&toolkit, "notConnected", None)));
    }
    let mut out = if toolkit == MAC {
        mac_check(&s, attempt).await
    } else {
        tokio::time::timeout(CALENDAR_WAIT, inspect(tools, &toolkit, attempt))
            .await
            .unwrap_or_else(|_| failure(&toolkit, Cause::Unreached))
    };
    out.can_connect = toolkit == MAC || s.chat.owner != "local";
    Ok(Json(out))
}
async fn mac_check(s: &Meetings, attempt: Option<&str>) -> Verdict {
    let Some(choices) = s.share.tools(s).choices() else {
        return verdict(MAC, "notConnected", None);
    };
    let mut out = verdict(MAC, "notConnected", None);
    if attempt.is_none()
        && choices
            .choice(MAC)
            .is_ok_and(|c| c.is_some_and(|c| c.id.is_none()))
    {
        return out;
    }
    let Ok(lease) = choices.lease(MAC, MAC, attempt) else {
        return verdict(MAC, "attention", Some("storage"));
    };
    match s.chat.calendar.access().await {
        Ok((access, _)) => {
            out.mac = Some(access.name());
            if access == calendar::Authorization::FullAccess {
                if choices.commit(&lease).is_err() {
                    return verdict(MAC, "attention", Some("storage"));
                }
                out.state = "connected";
                out.via = Some("mac");
            } else if attempt.is_some() {
                out.state = "attention";
                out.reason = Some("refused");
            }
            out
        }
        Err(_) => failure(MAC, Cause::Other),
    }
}

/// `POST /v3/connections/connect`: the page to open, or why there is none.
pub(in crate::desktop_chat) async fn connect_route(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<AppBody>,
) -> Result<Json<Value>> {
    this_mac_only(&phone)?;
    let toolkit = known(&body.toolkit)?;
    let client = body.attempt.as_deref().unwrap_or("");
    if toolkit == MAC {
        let c = s.share.tools(&s).choices().ok_or(Failure(CHANGED))?;
        c.begin(MAC, client, None)
            .and_then(|()| c.linked(MAC, client, MAC))
            .map_err(|_| Failure(CHANGED))?;
        return Ok(Json(json!({"mac":true})));
    }
    // Only a signed-in account connects through the server; the Mac's own Composio links are the
    // Swift app's, and never stand in for an account's.
    if s.chat.owner == "local" {
        return Ok(Json(json!({"reason": "signedOut"})));
    }
    Ok(Json(
        match s.share.tools(&s).start(&toolkit, client).await {
            Ok(url) => json!({"url": url}),
            Err(e) => json!({"reason": match e.cause {
                Cause::SignedOut => "signedOut",
                Cause::Unreached => "offline",
                Cause::Unsupported => "unavailable",
                Cause::Refused | Cause::Other => "unavailable",
            }}),
        },
    ))
}

/// `POST /v3/connections/disconnect`: this Mac stops reading and using the account at once, and
/// the server is asked to remove it. `reason` says why nothing was disconnected.
pub(in crate::desktop_chat) async fn disconnect_route(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<AppBody>,
) -> Result<Json<Value>> {
    this_mac_only(&phone)?;
    let toolkit = known(&body.toolkit)?;
    let tools = s.share.tools(&s);
    if toolkit == MAC {
        tools
            .choices()
            .ok_or(Failure(CHANGED))?
            .disconnect(MAC)
            .map_err(|_| Failure(CHANGED))?;
        return Ok(Json(json!({"disconnected":true})));
    }
    let stopped = tools.stop(&toolkit);
    if toolkit == "GMAIL" && stopped.is_ok() {
        super::super::auto_yes::revoke_mail(&s)?;
    }
    Ok(Json(match stopped {
        // `atProvider` is false when only this Mac stopped: the link still stands at the provider.
        Ok(id) => json!({"disconnected": true, "atProvider": tools.unlink(&id).await}),
        Err(e) => json!({"disconnected": false, "reason": match e.cause {
            Cause::Unsupported => "unsupported",
            Cause::Unreached => "offline",
            Cause::SignedOut => "signedOut",
            Cause::Refused | Cause::Other => "unavailable",
        }}),
    }))
}

/// What the main chat may know about the calendar when a message asks about it.
pub(in crate::desktop_chat) enum CalendarView {
    /// A calendar Arca can read, with what it holds in the window (possibly nothing).
    Events(Vec<arca_connectors::Item>),
    Partial(Vec<arca_connectors::Item>),
    /// No calendar is connected: this Mac's was never allowed and Google Calendar is not linked.
    NotConnected,
    /// One is connected, and reading it failed just now.
    Unreadable,
}

fn join(
    mut items: Vec<arca_connectors::Item>,
    google: Vec<arca_connectors::Item>,
    failed: bool,
) -> CalendarView {
    let mut seen = std::collections::HashSet::new();
    items.extend(google);
    items.retain(|e| {
        seen.insert((
            e.at,
            e.reference["endAt"].as_i64(),
            e.body.trim().to_lowercase(),
        ))
    });
    if failed {
        CalendarView::Partial(items)
    } else {
        CalendarView::Events(items)
    }
}
pub(super) async fn calendar_readable(c: &dyn Connections, start: i64, end: i64) -> CalendarView {
    let Some(choices) = c.choices() else {
        return CalendarView::NotConnected;
    };
    let Ok(stamp) = c.stamp() else {
        return CalendarView::Unreadable;
    };
    let mac = choices.lease(MAC, MAC, None).ok();
    let mut failed = false;
    let mut local = None;
    if let Some(lease) = mac {
        let read =
            tokio::task::spawn_blocking(move || arca_connectors::Calendar.for_meeting(start, end))
                .await;
        match read {
            Ok(Ok(events)) if choices.commit(&lease).is_ok() => local = Some(events),
            Ok(Err(arca_connectors::ReadError::NotAuthorized))
                if choices.choice(MAC).ok() == Some(None) =>
            {
                ()
            }
            _ => failed = true,
        }
    }
    if c.require(stamp).is_err() {
        return CalendarView::Unreadable;
    }
    let mut google = None;
    if choices
        .selected("GOOGLECALENDAR", Some(String::new()))
        .is_some()
    {
        if c.reload().await.is_err() {
            failed = true;
        } else if c.connected("GOOGLECALENDAR") && c.require(stamp).is_ok() {
            google = google_calendar(c, stamp, start, end).await;
            failed |= google.is_none();
        } else if choices.choice("GOOGLECALENDAR").ok().flatten().is_some() {
            failed = true;
        }
    }
    if c.require(stamp).is_err() {
        return CalendarView::Unreadable;
    }
    if local.is_none() && google.is_none() {
        return if failed {
            CalendarView::Unreadable
        } else {
            CalendarView::NotConnected
        };
    }
    join(
        local.unwrap_or_default(),
        google.unwrap_or_default(),
        failed,
    )
}

/// How long the main chat waits for a calendar before it answers without one.
const CALENDAR_WAIT: Duration = Duration::from_secs(20);

/// The calendar for one message of the main chat, with this profile's own connections.
pub(in crate::desktop_chat) async fn chat_calendar(
    chat: &Service,
    start: i64,
    end: i64,
) -> CalendarView {
    #[cfg(test)]
    if let Some(view) = test_tools::get(&chat.state) {
        return view();
    }
    let share = profile(chat);
    match tokio::time::timeout(CALENDAR_WAIT, share.tools.calendar_view(start, end)).await {
        Ok(view) => view,
        Err(_) => CalendarView::Unreadable,
    }
}

/// Tests give a profile's chat its own calendar, so none reaches this Mac's calendar or keys.
#[cfg(test)]
pub(in crate::desktop_chat) mod test_tools {
    use super::*;
    use std::sync::{LazyLock, Mutex};
    type View = Arc<dyn Fn() -> CalendarView + Send + Sync>;
    static VIEWS: LazyLock<Mutex<HashMap<PathBuf, View>>> = LazyLock::new(Default::default);
    pub(in crate::desktop_chat) fn set(
        state: &FsPath,
        view: impl Fn() -> CalendarView + Send + Sync + 'static,
    ) {
        VIEWS
            .lock()
            .unwrap()
            .insert(state.to_owned(), Arc::new(view));
    }
    pub(super) fn get(state: &FsPath) -> Option<View> {
        VIEWS.lock().unwrap().get(state).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    type Deleted = Arc<Mutex<Vec<(String, Option<String>)>>>;

    /// A server that lists what it was given, answers tool calls as scripted and records deletes.
    #[derive(Default, Clone)]
    struct Server {
        gate: Arc<Mutex<Option<Arc<Gate>>>>,
        calls: Arc<Mutex<Vec<String>>>,
        link_id: Arc<Mutex<String>>,
        list: Arc<Mutex<Value>>,
        tool: Arc<Mutex<(u16, Value)>>,
        deleted: Deleted,
        delete_status: Arc<Mutex<u16>>,
    }
    #[derive(Default)]
    struct Gate {
        entered: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }
    impl Gate {
        async fn hold(&self) {
            self.entered.notify_one();
            self.release.notified().await;
        }
    }
    async fn serve(server: Server) -> String {
        use axum::extract::Path;
        use axum::http::{HeaderMap, StatusCode};
        use axum::routing::{delete, get, post};
        let link_id = server.link_id.clone();
        let (list, tool, deleted, status) = (
            server.list.clone(),
            server.tool.clone(),
            server.deleted.clone(),
            server.delete_status.clone(),
        );
        let gate = server.gate.clone();
        let calls = server.calls.clone();
        let app = Router::new()
            .route(
                "/connected_accounts",
                get(move || {
                    let list = list.lock().unwrap().clone();
                    async move { Json(list) }
                }),
            )
            .route(
                "/tools/execute/{slug}",
                post(move |Path(_): Path<String>, Json(request):Json<Value>| {
                    calls.lock().unwrap().push(request["connected_account_id"].as_str().unwrap().into());
                    let (code, body) = tool.lock().unwrap().clone();
                    let pause=gate.lock().unwrap().take();
                    async move {
                        if let Some(g)=pause { g.hold().await; }
                        (StatusCode::from_u16(code).unwrap(), Json(body)) }
                }),
            )
            .route(
                "/auth_configs",
                get(|| async { Json(json!({"items": [{"id": "ac_1"}]})) }),
            )
            .route(
                "/connected_accounts/link",
                post(move || {
                    let id = link_id.lock().unwrap().clone();
                    async move {
                        Json(json!({"redirect_url": "https://connect.composio.dev/link/slack", "connected_account_id": id}))
                    }
                }),
            )
            .route(
                "/connected_accounts/{id}",
                delete(move |Path(id): Path<String>, headers: HeaderMap| {
                    let device = headers
                        .get("x-arca-device")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    deleted.lock().unwrap().push((id, device));
                    let code = *status.lock().unwrap();
                    async move { StatusCode::from_u16(code).unwrap() }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }
    fn account(id: &str, status: &str, toolkit: &str) -> Value {
        json!({"id": id, "status": status, "toolkit": {"slug": toolkit}})
    }
    fn cloud(base: &str, signed_in: bool) -> Cloud {
        Cloud::new(
            base,
            "user-a",
            "fixture-profile",
            Box::new(move || signed_in.then(|| "d1.dev.sig".to_owned())),
        )
    }
    fn read_ok(body: Value) -> (u16, Value) {
        (200, json!({"successful": true, "data": body}))
    }

    #[tokio::test]
    async fn connected_is_shown_only_after_a_read_through_the_link_worked() {
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items": [
            account("ca_1", "ACTIVE", "gmail"), account("ca_2", "ACTIVE", "gmail"),
            account("ca_3", "ACTIVE", "slack"), account("ca_4", "EXPIRED", "googlecalendar")]});
        let c = cloud(&serve(server.clone()).await, true);

        *server.tool.lock().unwrap() =
            read_ok(json!({"response_data": {"emailAddress": "owner@example.com"}}));
        let gmail = check(&c, true, "GMAIL").await;
        assert_eq!(
            (gmail.state, gmail.account.as_deref()),
            ("connected", Some("owner@example.com"))
        );
        assert_eq!(
            gmail.other_accounts, 1,
            "a second Google account is named, not silently read"
        );

        // The link says ACTIVE but the app refuses the read: not connected, and told so.
        *server.tool.lock().unwrap() = (403, json!({}));
        let slack = check(&c, true, "SLACK").await;
        assert_eq!((slack.state, slack.reason), ("attention", Some("refused")));
        *server.tool.lock().unwrap() = (200, json!({"successful": false}));
        assert_eq!(check(&c, true, "SLACK").await.state, "attention");
        // A server that errors is a failure to read, not a verdict on the link.
        *server.tool.lock().unwrap() = (502, json!({}));
        let down = check(&c, true, "SLACK").await;
        assert_eq!((down.state, down.reason), ("failed", Some("unavailable")));

        // A link that expired needs the person; nothing is read through it.
        let calendar = check(&c, true, "GOOGLECALENDAR").await;
        assert_eq!(
            (calendar.state, calendar.reason, calendar.account),
            ("attention", Some("expired"), None)
        );
        assert_eq!(check(&c, true, "GMAIL").await.state, "failed");
    }

    #[tokio::test]
    async fn a_declined_page_a_closed_page_no_link_and_no_network_each_have_their_own_answer() {
        let server = Server::default();
        let base = serve(server.clone()).await;
        let c = cloud(&base, true);
        let one = |status: &str| json!({"items": [account("ca_1", status, "slack")]});

        *server.list.lock().unwrap() = json!({"items": []});
        let none = check(&c, true, "SLACK").await;
        assert_eq!((none.state, none.reason), ("notConnected", None));
        *server.list.lock().unwrap() = one("INITIATED");
        let pending = check(&c, true, "SLACK").await;
        assert_eq!(
            (pending.state, pending.reason),
            ("notConnected", Some("pending"))
        );
        *server.list.lock().unwrap() = one("FAILED");
        let declined = check(&c, true, "SLACK").await;
        assert_eq!(
            (declined.state, declined.reason),
            ("failed", Some("declined"))
        );

        let offline = check(&cloud("http://127.0.0.1:9", true), true, "SLACK").await;
        assert_eq!((offline.state, offline.reason), ("failed", Some("offline")));
        let out = check(&cloud(&base, false), false, "SLACK").await;
        assert_eq!(
            (out.state, out.reason, out.can_connect),
            ("notConnected", Some("signedOut"), false)
        );
    }

    fn cloud_in(base: &str, dir: &FsPath) -> Cloud {
        cloud(base, true).remembering(dir)
    }

    #[tokio::test]
    async fn disconnect_asks_the_server_to_remove_the_account_it_reads() {
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items": [account("ca_1", "ACTIVE", "slack")]});
        *server.delete_status.lock().unwrap() = 200;
        let dir = tempfile::tempdir().unwrap();
        let c = cloud_in(&serve(server.clone()).await, dir.path());
        c.refresh().await;
        assert!(
            c.disconnect("SLACK").await.unwrap(),
            "the server removed it"
        );
        assert_eq!(
            *server.deleted.lock().unwrap(),
            vec![("ca_1".to_owned(), Some("d1.dev.sig".to_owned()))]
        );
        assert!(
            c.disconnect("GMAIL").await.is_err(),
            "nothing linked, nothing disconnected"
        );
        assert_eq!(server.deleted.lock().unwrap().len(), 1);
    }

    /// The server of today has no delete route. The Mac must still stop at once, and keep
    /// stopping after a restart, until the person connects again.
    #[tokio::test]
    async fn without_a_delete_route_this_mac_stops_reading_at_once_and_after_a_restart() {
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items": [
            account("ca_1", "ACTIVE", "gmail"), account("ca_2", "ACTIVE", "gmail"),
            account("ca_3", "ACTIVE", "slack")]});
        *server.tool.lock().unwrap() =
            read_ok(json!({"response_data": {"emailAddress": "owner@example.com"}}));
        *server.delete_status.lock().unwrap() = 404;
        let base = serve(server.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let c = cloud_in(&base, dir.path());
        assert_eq!(check(&c, true, "GMAIL").await.state, "connected");

        // Only this Mac stopped: the answer says the link still stands at the provider.
        assert!(!c.disconnect("GMAIL").await.unwrap());
        assert!(!c.connected("GMAIL"));
        assert!(
            c.tool("GMAIL", "GMAIL_GET_PROFILE", json!({}))
                .await
                .is_err()
        );
        let calls = server.deleted.lock().unwrap().len();
        assert_eq!(calls, 1, "the server was asked once");

        // The provider still lists both accounts as ACTIVE; neither is read, not even the second.
        let after = check(&c, true, "GMAIL").await;
        assert_eq!(
            (after.state, after.reason, after.account.as_deref()),
            ("notConnected", None, None)
        );
        // The background mail import and the Gmail panel read the links the same way.
        assert!(c.choices.selected("GMAIL", Some("ca_2".into())).is_none());
        assert!(
            c.gmail_read("ca_2", crate::desktop_chat::meetings::gmail::Read::Profile)
                .await
                .is_err()
        );
        // Slack, which was not disconnected, is untouched.
        assert!(c.connected("SLACK"));

        // A new process: same folder, nothing in memory.
        let restarted = cloud_in(&base, dir.path());
        assert_eq!(check(&restarted, true, "GMAIL").await.state, "notConnected");
        assert!(!restarted.connected("GMAIL"));
    }

    #[tokio::test]
    async fn only_the_new_attempt_can_restore_the_same_or_a_different_account() {
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items": [account("ca_1", "ACTIVE", "slack")]});
        *server.delete_status.lock().unwrap() = 404;
        *server.tool.lock().unwrap() = read_ok(json!({"team": {"name": "Pilot team"}}));
        let dir = tempfile::tempdir().unwrap();
        let c = cloud_in(&serve(server.clone()).await, dir.path());
        c.refresh().await;
        c.disconnect("SLACK").await.unwrap();
        assert!(!c.connected("SLACK"));
        // The person connects again: the server hands back the same account.
        *server.link_id.lock().unwrap() = "ca_1".into();
        assert_eq!(
            c.start("SLACK", "first").await.unwrap(),
            "https://connect.composio.dev/link/slack"
        );
        assert_eq!(check(&c, true, "SLACK").await.state, "notConnected");
        let back = inspect(&c, "SLACK", Some("first")).await;
        assert_eq!(
            (back.state, back.account.as_deref()),
            ("connected", Some("Pilot team"))
        );
        // A different account requires its own attempt too.
        c.disconnect("SLACK").await.unwrap();
        *server.list.lock().unwrap() = json!({"items": [account("ca_1", "ACTIVE", "slack"), account("ca_9", "ACTIVE", "slack")]});
        c.refresh().await;
        assert!(!c.connected("SLACK"));
        *server.link_id.lock().unwrap() = "ca_9".into();
        c.start("SLACK", "second").await.unwrap();
        assert_eq!(
            inspect(&c, "SLACK", Some("second")).await.state,
            "connected"
        );
        assert_eq!(c.standing("SLACK").ids, vec!["ca_9".to_owned()]);
    }

    #[tokio::test]
    async fn the_route_answers_not_connected_after_a_disconnect_and_names_what_stayed() {
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items": [account("ca_1", "ACTIVE", "gmail")]});
        *server.tool.lock().unwrap() = read_ok(json!({"emailAddress": "owner@example.com"}));
        *server.delete_status.lock().unwrap() = 404;
        let dir = tempfile::tempdir().unwrap();
        let cloud = cloud_in(&serve(server).await, dir.path());
        let app = super::super::super::tests::service_with(dir.path(), Share::new(Arc::new(cloud)));
        let body = || {
            Json(AppBody {
                attempt: None,
                cancel: false,
                toolkit: "gmail".into(),
            })
        };
        let Json(seen) = check_route(State(app.clone()), None, body()).await.unwrap();
        assert_eq!(seen.state, "connected");
        let Json(reply) = disconnect_route(State(app.clone()), None, body())
            .await
            .unwrap();
        assert_eq!(reply, json!({"disconnected": true, "atProvider": false}));
        let Json(seen) = check_route(State(app), None, body()).await.unwrap();
        assert_eq!((seen.state, seen.account), ("notConnected", None));
    }

    /// The signed-out Mac user's links are the Swift app's file: Arca leaves the file alone and
    /// simply stops using the account.
    #[tokio::test]
    async fn a_signed_out_mac_stops_using_a_disconnected_account_and_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("connections.json");
        let body = r#"{"composioApiKey":"k","userId":"u","connectedAccounts":{"SLACK":"ca_s","GMAIL":"ca_g"}}"#;
        std::fs::write(&file, body).unwrap();
        let composio = || Composio {
            path: std::sync::OnceLock::from(Some(file.clone())),
            base: COMPOSIO.into(),
            http: reqwest::Client::new(),
            choices: {
                let c = Choices::default();
                c.at(dir.path());
                c
            },
        };
        let c = composio();
        assert!(c.connected("SLACK"));
        assert!(!c.disconnect("SLACK").await.unwrap());
        assert!(!c.connected("SLACK"));
        assert!(c.connected("GMAIL"));
        assert!(
            c.tool("SLACK", "SLACK_FETCH_TEAM_INFO", json!({}))
                .await
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            body,
            "the Swift app's file is untouched"
        );
        assert!(!composio().connected("SLACK"), "also after a restart");
        assert!(
            c.disconnect("SLACK").await.is_err(),
            "nothing left to disconnect"
        );
    }

    /// The signed-out Mac user's links live in a file the Swift app writes; they stay out of this.
    #[tokio::test]
    async fn a_signed_out_mac_cannot_start_a_connection_here() {
        let app = super::super::super::tests::service_with(
            tempfile::tempdir().unwrap().path(),
            Share::new(Arc::new(Offline)),
        );
        let Json(reply) = connect_route(
            State(app),
            None,
            Json(AppBody {
                attempt: None,
                cancel: false,
                toolkit: "slack".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(reply, json!({"reason": "signedOut"}));
    }

    #[test]
    fn an_account_name_is_one_short_line() {
        assert_eq!(label("  Acme \n\t Co  ").as_deref(), Some("Acme Co"));
        assert_eq!(label("\u{7}\u{7}"), None);
        assert_eq!(label(&"x".repeat(300)).unwrap().chars().count(), 80);
    }

    #[tokio::test]
    async fn corrupt_choices_fail_closed_and_concurrent_disconnects_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let c = cloud_in("http://127.0.0.1:9", dir.path());
        std::thread::scope(|s| {
            for app in ["GMAIL", "SLACK", MAC] {
                let choices = &c.choices;
                s.spawn(move || choices.disconnect(app).unwrap());
            }
        });
        let other = cloud_in("http://127.0.0.1:9", dir.path());
        for app in ["GMAIL", "SLACK", MAC] {
            assert_eq!(other.choices.selected(app, Some("old".into())), None);
        }
        fs::write(dir.path().join("connection-choices.json"), b"{").unwrap();
        assert_eq!(check(&other, true, "GMAIL").await.reason, Some("storage"));
        assert!(other.choices.lease("GMAIL", "old", None).is_err());
        assert!(other.choices.disconnect("SLACK").is_err());
    }

    #[tokio::test]
    async fn disconnected_read_cannot_commit_or_use_a_cached_selection() {
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items":[account("ca_a","ACTIVE","gmail")]});
        *server.tool.lock().unwrap() = read_ok(json!({"emailAddress":"a@example.com"}));
        *server.delete_status.lock().unwrap() = 404;
        let gate = Arc::new(Gate::default());
        *server.gate.lock().unwrap() = Some(gate.clone());
        let c = Arc::new(cloud(&serve(server.clone()).await, true));
        let copy = c.clone();
        let read = tokio::spawn(async move { check(&*copy, true, "GMAIL").await });
        tokio::time::timeout(Duration::from_secs(10), gate.entered.notified())
            .await
            .expect("request did not reach the test server");
        let cached = c.lease("GMAIL").unwrap();
        c.disconnect("GMAIL").await.unwrap();
        gate.release.notify_one();
        assert_ne!(read.await.unwrap().state, "connected");
        assert!(
            c.execute(&cached, "GMAIL_GET_PROFILE", json!({}))
                .await
                .is_err()
        );
        assert_eq!(*server.calls.lock().unwrap(), ["ca_a"]);
        assert!(!c.connected("GMAIL"));
    }
    #[tokio::test]
    async fn disconnect_while_waiting_for_upload_url_prevents_the_put() {
        use axum::routing::{post, put};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let url = format!("{base}/put");
        let gate = Arc::new(Gate::default());
        let held = gate.clone();
        let puts = Arc::new(Mutex::new(0));
        let sent = puts.clone();
        let app = Router::new()
            .route(
                "/files/upload/request",
                post(move || async move {
                    held.hold().await;
                    Json(json!({"key":"key","new_presigned_url":url}))
                }),
            )
            .route(
                "/put",
                put(move || async move {
                    *sent.lock().unwrap() += 1;
                }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let c = Arc::new(cloud(&base, true));
        c.standing
            .lock()
            .unwrap()
            .entry("GMAIL".into())
            .or_default()
            .ids
            .push("ca_a".into());
        let copy = c.clone();
        let uploading = tokio::spawn(async move {
            let file = Attachment {
                name: "notes.pdf".into(),
                mimetype: "application/pdf",
                bytes: b"%PDF".to_vec(),
            };
            copy.upload("GMAIL", "GMAIL_SEND_EMAIL", copy.stamp().unwrap(), &file)
                .await
        });
        tokio::time::timeout(Duration::from_secs(10), gate.entered.notified())
            .await
            .expect("request did not reach the test server");
        c.choices.disconnect("GMAIL").unwrap();
        gate.release.notify_one();
        assert_eq!(uploading.await.unwrap().unwrap_err().message, CHANGED);
        assert_eq!(*puts.lock().unwrap(), 0);
    }
    #[tokio::test]
    async fn new_mailbox_replaces_owner_and_invalidates_approval_and_auto_yes() {
        use super::super::super::auto_yes;
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items":[account("ca_a","ACTIVE","gmail")]});
        *server.tool.lock().unwrap() = read_ok(json!({"emailAddress":"a@example.com"}));
        *server.delete_status.lock().unwrap() = 404;
        let dir = tempfile::tempdir().unwrap();
        let c = Arc::new(cloud_in(&serve(server.clone()).await, dir.path()));
        let app = super::super::super::tests::service_with(dir.path(), Share::new(c.clone()));
        assert_eq!(
            app.share.owner(&app).await.as_deref(),
            Some("a@example.com")
        );
        let approval = c.sender().unwrap();
        let old_stamp = c.stamp().unwrap();
        for kind in ["gmailImport", "gmailAnalysis"] {
            auto_yes::allow_test(&app, kind, "scope", 0);
        }
        let _ = disconnect_route(
            State(app.clone()),
            None,
            Json(AppBody {
                toolkit: "GMAIL".into(),
                attempt: None,
                cancel: false,
            }),
        )
        .await
        .unwrap();
        *server.link_id.lock().unwrap() = "ca_b".into();
        *server.list.lock().unwrap() =
            json!({"items":[account("failed","FAILED","gmail"),account("ca_a","ACTIVE","gmail")]});
        c.start("GMAIL", "new").await.unwrap();
        assert_eq!(
            inspect(&*c, "GMAIL", Some("new")).await.reason,
            Some("pending")
        );
        assert!(app.share.owner(&app).await.is_none());
        *server.list.lock().unwrap() =
            json!({"items":[account("ca_a","ACTIVE","gmail"),account("ca_b","ACTIVE","gmail")]});
        *server.tool.lock().unwrap() = read_ok(json!({"emailAddress":"b@example.com"}));
        assert_eq!(inspect(&*c, "GMAIL", Some("new")).await.state, "connected");
        assert_ne!(approval, c.sender().unwrap());
        assert!(
            c.tool_at("GMAIL", "GMAIL_SEND_EMAIL", json!({}), old_stamp)
                .await
                .is_err()
        );
        assert_eq!(
            app.share.owner(&app).await.as_deref(),
            Some("b@example.com")
        );
        for kind in ["gmailImport", "gmailAnalysis"] {
            assert!(auto_yes::grant(&app, kind, "scope").is_none());
        }
        assert_eq!(*server.calls.lock().unwrap(), ["ca_a", "ca_b", "ca_b"]);
    }
    #[test]
    fn empty_proofs_and_untrusted_redirects_are_rejected() {
        for app in APPS {
            for v in [json!({}), json!(null), json!({"response_data":{}})] {
                assert!(proof(app, &v).is_err());
            }
        }
        assert!(proof("GOOGLECALENDAR", &json!({"items":[]})).is_ok());
        assert!(proof("SLACK", &json!({"ok":false,"team":{"name":"test"}})).is_err());
        for url in [
            "http://connect.composio.dev/link/x",
            "https://connect.composio.dev.fake.invalid/link/x",
            "https://connect.composio.dev@fake.invalid/link/x",
            "https://connect.composio.dev:444/link/x",
            "https://connect.composio.dev/other",
        ] {
            assert!(!sign_in_url(url));
        }
    }
    #[tokio::test]
    async fn mac_switch_stops_both_readers_and_partial_days_keep_one_copy() {
        let c = cloud("http://127.0.0.1:9", true);
        c.choices.disconnect(MAC).unwrap();
        c.choices.disconnect("GOOGLECALENDAR").unwrap();
        assert!(matches!(
            c.calendar_view(0, 1).await,
            CalendarView::NotConnected
        ));
        assert!(c.calendar(0, 1).await.is_empty());
        let events = || {
            google_events(
                &json!({"items":[{"id":"one","summary":"Away","start":{"date":"2026-12-01"},"end":{"date":"2026-12-02"}}]}),
            )
        };
        let CalendarView::Partial(items) = join(events(), events(), true) else {
            panic!()
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].reference["allDay"], true);
    }
}
