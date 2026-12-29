//! "Is this app connected?", answered with one real read instead of the mere existence of a link:
//! Gmail's profile, the calendar list, the Slack workspace. The same answer feeds every card in
//! the window (chat, Settings, sharing), and the main chat's calendar lines.
use super::*;

/// The apps a person can connect here, as Composio names them.
pub(in crate::desktop_chat) const APPS: [&str; 3] = ["GMAIL", "GOOGLECALENDAR", "SLACK"];

#[derive(Deserialize)]
pub(in crate::desktop_chat) struct AppBody {
    toolkit: String,
}

/// What a card shows. `state` is one of `notConnected`, `connected`, `attention` (a link exists
/// that no longer works) and `failed` (nothing could be read); `reason` says why when that helps.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(in crate::desktop_chat) struct Verdict {
    toolkit: String,
    state: &'static str,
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

/// One read through the link; the account name it reports, when it reports one.
async fn read(
    tools: &dyn Connections,
    toolkit: &str,
) -> std::result::Result<Option<String>, ToolError> {
    let slug = match toolkit {
        "GMAIL" => "GMAIL_GET_PROFILE",
        "GOOGLECALENDAR" => "GOOGLECALENDAR_LIST_CALENDARS",
        _ => "SLACK_FETCH_TEAM_INFO",
    };
    let data = tools.tool(toolkit, slug, json!({})).await?;
    let data = data.get("response_data").unwrap_or(&data);
    Ok(match toolkit {
        "GMAIL" => data["emailAddress"]
            .as_str()
            .filter(|e| valid_email(e))
            .map(str::to_owned),
        // The primary calendar is named after the account's address.
        "GOOGLECALENDAR" => data["items"]
            .as_array()
            .and_then(|list| list.iter().find(|c| c["primary"] == true))
            .and_then(|c| {
                c["id"]
                    .as_str()
                    .filter(|id| valid_email(id))
                    .or(c["summary"].as_str())
            })
            .and_then(label),
        _ => data["team"]["name"]
            .as_str()
            .or(data["team"]["domain"].as_str())
            .and_then(label),
    })
}

/// Reads the server's list again, then proves the link by reading through it.
pub(in crate::desktop_chat) async fn check(
    tools: &dyn Connections,
    signed_in: bool,
    toolkit: &str,
) -> Verdict {
    let mut out = match tools.reload().await {
        Err(Cause::SignedOut) => verdict(toolkit, "notConnected", Some("signedOut")),
        Err(Cause::Refused) => verdict(toolkit, "attention", Some("refused")),
        // The server could not be asked: say that, not "not connected".
        Err(_) => verdict(toolkit, "failed", Some("offline")),
        Ok(()) => {
            let standing = tools.standing(toolkit);
            let mut out = if standing.active {
                match read(tools, toolkit).await {
                    Ok(account) => Verdict {
                        account,
                        ..verdict(toolkit, "connected", None)
                    },
                    Err(e) => match e.cause {
                        Cause::Refused => verdict(toolkit, "attention", Some("refused")),
                        Cause::Unreached => verdict(toolkit, "failed", Some("offline")),
                        Cause::SignedOut => verdict(toolkit, "notConnected", Some("signedOut")),
                        Cause::Other | Cause::Unsupported => {
                            verdict(toolkit, "failed", Some("unavailable"))
                        }
                    },
                }
            } else {
                match standing.stalled.as_deref() {
                    None => verdict(toolkit, "notConnected", None),
                    Some("INITIATED" | "INITIALIZING") => {
                        verdict(toolkit, "notConnected", Some("pending"))
                    }
                    Some("FAILED") => verdict(toolkit, "failed", Some("declined")),
                    Some(_) => verdict(toolkit, "attention", Some("expired")),
                }
            };
            if out.state == "connected" {
                out.via = (toolkit == "GOOGLECALENDAR").then_some("google");
                out.other_accounts = standing.others;
            }
            out
        }
    };
    out.can_connect = signed_in;
    out
}

fn known(toolkit: &str) -> Result<String> {
    let toolkit = toolkit.to_ascii_uppercase();
    if APPS.contains(&toolkit.as_str()) {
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
    let mut out = check(s.share.tools(&s), s.chat.owner != "local", &toolkit).await;
    if toolkit == "GOOGLECALENDAR" {
        // This Mac's own calendar needs no sign-in on a web page: it is allowed in macOS.
        let access = s.chat.calendar.access().await.ok().map(|(a, _)| a);
        out.mac = access.map(calendar::Authorization::name);
        if out.state != "connected" && access == Some(calendar::Authorization::FullAccess) {
            let now = now();
            let read = tokio::task::spawn_blocking(move || {
                arca_connectors::Calendar.for_meeting(now, now + 3_600_000)
            })
            .await;
            if matches!(read, Ok(Ok(_))) {
                out = Verdict {
                    via: Some("mac"),
                    mac: out.mac,
                    can_connect: out.can_connect,
                    ..verdict(&toolkit, "connected", None)
                };
            }
        }
    }
    Ok(Json(out))
}

/// `POST /v3/connections/connect`: the page to open, or why there is none.
pub(in crate::desktop_chat) async fn connect_route(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<AppBody>,
) -> Result<Json<Value>> {
    this_mac_only(&phone)?;
    let toolkit = known(&body.toolkit)?;
    // Only a signed-in account connects through the server; the Mac's own Composio links are the
    // Swift app's, and never stand in for an account's.
    if s.chat.owner == "local" {
        return Ok(Json(json!({"reason": "signedOut"})));
    }
    Ok(Json(match s.share.tools(&s).connect(&toolkit).await {
        Ok(url) => json!({"url": url}),
        Err(e) => json!({"reason": match e.cause {
            Cause::SignedOut => "signedOut",
            Cause::Unreached => "offline",
            Cause::Unsupported => "unavailable",
            Cause::Refused | Cause::Other => "failed",
        }}),
    }))
}

/// `POST /v3/connections/disconnect`: removes the account Arca reads. `reason` tells the window
/// what to say when the server cannot do it.
pub(in crate::desktop_chat) async fn disconnect_route(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(body): Json<AppBody>,
) -> Result<Json<Value>> {
    this_mac_only(&phone)?;
    let toolkit = known(&body.toolkit)?;
    let tools = s.share.tools(&s);
    tools.refresh().await;
    Ok(Json(match tools.disconnect(&toolkit).await {
        Ok(()) => json!({"disconnected": true}),
        Err(e) => json!({"disconnected": false, "reason": match e.cause {
            Cause::Unsupported => "unsupported",
            Cause::Unreached => "offline",
            Cause::SignedOut => "signedOut",
            Cause::Refused | Cause::Other => "failed",
        }}),
    }))
}

/// What the main chat may know about the calendar when a message asks about it.
pub(in crate::desktop_chat) enum CalendarView {
    /// A calendar Arca can read, with what it holds in the window (possibly nothing).
    Events(Vec<arca_connectors::Item>),
    /// No calendar is connected: this Mac's was never allowed and Google Calendar is not linked.
    NotConnected,
    /// One is connected, and reading it failed just now.
    Unreadable,
}

/// This Mac's calendar first, then the connected Google Calendar, for `start..end` (ms).
pub(super) async fn calendar_readable(c: &dyn Connections, start: i64, end: i64) -> CalendarView {
    let mac =
        tokio::task::spawn_blocking(move || arca_connectors::Calendar.for_meeting(start, end))
            .await;
    let mac_ok = match mac {
        Ok(Ok(items)) if !items.is_empty() => return CalendarView::Events(items),
        Ok(Ok(_)) => true,
        _ => false,
    };
    if c.connected("GOOGLECALENDAR") {
        return match google_calendar(c, start, end).await {
            Some(items) => CalendarView::Events(items),
            None if mac_ok => CalendarView::Events(vec![]),
            None => CalendarView::Unreadable,
        };
    }
    if mac_ok {
        CalendarView::Events(vec![])
    } else {
        CalendarView::NotConnected
    }
}

/// How long the main chat waits for a calendar before it answers without one.
const CALENDAR_WAIT: Duration = Duration::from_secs(20);

/// The calendar for one message of the main chat, with this profile's own connections.
pub(in crate::desktop_chat) async fn chat_calendar(
    owner: &str,
    state: &FsPath,
    start: i64,
    end: i64,
) -> CalendarView {
    #[cfg(test)]
    if let Some(view) = test_tools::get(state) {
        return view();
    }
    let share = Share::for_owner(owner, state);
    share.tools.bind(owner, state);
    share.tools.refresh().await;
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
        list: Arc<Mutex<Value>>,
        tool: Arc<Mutex<(u16, Value)>>,
        deleted: Deleted,
        delete_status: Arc<Mutex<u16>>,
    }
    async fn serve(server: Server) -> String {
        use axum::extract::Path;
        use axum::http::{HeaderMap, StatusCode};
        use axum::routing::{delete, get, post};
        let (list, tool, deleted, status) = (
            server.list.clone(),
            server.tool.clone(),
            server.deleted.clone(),
            server.delete_status.clone(),
        );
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
                post(move |Path(_): Path<String>| {
                    let (code, body) = tool.lock().unwrap().clone();
                    async move { (StatusCode::from_u16(code).unwrap(), Json(body)) }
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
        tokio::time::sleep(CLOUD_FRESH).await;
        *server.list.lock().unwrap() = one("INITIATED");
        let pending = check(&c, true, "SLACK").await;
        assert_eq!(
            (pending.state, pending.reason),
            ("notConnected", Some("pending"))
        );
        tokio::time::sleep(CLOUD_FRESH).await;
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

    #[tokio::test]
    async fn disconnect_removes_only_the_account_arca_reads_and_says_when_the_server_cannot() {
        let server = Server::default();
        *server.list.lock().unwrap() = json!({"items": [account("ca_1", "ACTIVE", "slack")]});
        *server.delete_status.lock().unwrap() = 200;
        let c = cloud(&serve(server.clone()).await, true);
        c.refresh().await;
        c.disconnect("SLACK").await.unwrap();
        assert_eq!(
            *server.deleted.lock().unwrap(),
            vec![("ca_1".to_owned(), Some("d1.dev.sig".to_owned()))]
        );
        assert!(
            c.disconnect("GMAIL").await.is_err(),
            "nothing linked, nothing deleted"
        );
        assert_eq!(server.deleted.lock().unwrap().len(), 1);
        // The server of today has no delete: the window is told to send the person to the web page.
        *server.delete_status.lock().unwrap() = 404;
        tokio::time::sleep(CLOUD_FRESH).await;
        c.refresh().await;
        assert_eq!(
            c.disconnect("SLACK").await.unwrap_err().cause,
            Cause::Unsupported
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
}
