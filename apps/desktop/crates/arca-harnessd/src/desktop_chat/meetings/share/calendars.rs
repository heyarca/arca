//! Per-profile read consent. Missing choices preserve legacy meeting lookups only.
//! Only a positive probe or explicit disconnect replaces a choice. Attempts are
//! process-local and never survive a restart or a newer attempt for that source.
use super::*;
use crate::desktop_chat::{calendar::Authorization, idle::FromPhone};
use arca_connectors::Item;
use std::time::Instant;
pub(in crate::desktop_chat) const MAC: &str = "MACCALENDAR";
pub(in crate::desktop_chat) const GOOGLE: &str = "GOOGLECALENDAR";
const STALE: Failure = Failure("disconnected while working");
const OFFLINE: Failure = Failure("offline");
const REFUSED: Failure = Failure("refused");
const EXPIRED: Failure = Failure("expired");
const LIMIT: Duration = Duration::from_secs(120);

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub(in crate::desktop_chat) struct Choice {
    id: Option<String>,
    generation: Uuid,
    name: Option<String>,
}
pub(in crate::desktop_chat) type Choices = HashMap<String, Choice>;
struct Attempt {
    client: String,
    at: Instant,
    target: Option<String>,
    done: Option<Value>,
    card: Option<String>,
    busy: bool,
}
#[derive(Default)]
pub(in crate::desktop_chat) struct Links {
    attempts: std::sync::Mutex<HashMap<String, Attempt>>,
    #[cfg(test)]
    pub(in crate::desktop_chat) fake: std::sync::OnceLock<String>,
}
fn path(s: &Service) -> PathBuf {
    s.state.join("calendar-choices.json")
}
pub(in crate::desktop_chat) fn choices(s: &Service) -> Option<Choices> {
    let path = path(s);
    if !path.try_exists().ok()? {
        return Some(Choices::new());
    }
    let map: Choices = read(&path).ok()?;
    map.iter()
        .all(|(k, v)| {
            matches!(k.as_str(), MAC | GOOGLE)
                && v.id
                    .as_ref()
                    .is_none_or(|i| !i.is_empty() && (k != MAC || i == MAC))
        })
        .then_some(map)
}
/// Serialize the final local recipient check and first save with connect/disconnect.
/// The callback only reads local choices and writes the receipt.
pub(super) fn with_stable_choices<T>(s: &Service, commit: impl FnOnce() -> Result<T>) -> Result<T> {
    let _guard = s.calendar.links.attempts.lock().map_err(|_| STALE)?;
    commit()
}
pub(in crate::desktop_chat) fn enabled(c: &Choices, k: &str) -> bool {
    c.get(k).is_none_or(|v| v.id.is_some())
}
pub(in crate::desktop_chat) fn account<'a>(c: &'a Choices, k: &str) -> Option<&'a str> {
    c.get(k)?.id.as_deref()
}
tokio::task_local! {pub(in crate::desktop_chat) static INVITATION:Option<Value>;}
pub(in crate::desktop_chat) fn validate(s: &Service, event: &Value) -> Result<()> {
    let k = event["source"].as_str().ok_or(STALE)?;
    let map = choices(s).ok_or(STALE)?;
    if enabled(&map, k) && json!(map.get(k)) == event["choice"] {
        Ok(())
    } else {
        Err(STALE)
    }
}
fn cloud(s: &Service) -> Cloud {
    #[cfg(test)]
    if let Some(base) = s.calendar.links.fake.get() {
        return Cloud::new(base, "fake", "fixture", Box::new(|| Some("fixture".into())));
    }
    Cloud::new(
        ARCA_CLOUD,
        &s.owner,
        s.state
            .file_name()
            .and_then(|p| p.to_str())
            .unwrap_or_default(),
        Box::new(arca_relay_link::device_credential),
    )
}
fn local_config(c: &Cloud) -> Result<Config> {
    let path = connections_path(&c.owner, std::env::home_dir()).ok_or(REFUSED)?;
    read(&path).map_err(|_| Failure("signedOut"))
}
async fn rows(c: &Cloud, id: &str, slug: &str, args: Value) -> Result<Value> {
    let op = format!("tools/execute/GOOGLECALENDAR_{slug}");
    let mut body = json!({"connected_account_id":id,"arguments":args});
    let v: Value = if c.owner == "local" {
        let cfg = local_config(c)?;
        if cfg.connected_accounts.get(GOOGLE).map(String::as_str) != Some(id) {
            return Err(STALE);
        }
        body["user_id"] = json!(cfg.user_id.unwrap_or_default());
        c.http
            .post(format!("{COMPOSIO}/{op}"))
            .header("x-api-key", cfg.composio_api_key.ok_or(REFUSED)?)
            .json(&body)
            .send()
            .await
            .map_err(|_| OFFLINE)?
            .error_for_status()
            .map_err(|_| REFUSED)?
            .json()
            .await
            .map_err(|_| REFUSED)?
    } else {
        c.json(c.http.post(format!("{}/{op}", c.base)).json(&body))
            .await
            .map_err(|_| OFFLINE)?
    };
    let data = v["data"].get("response_data").unwrap_or(&v["data"]);
    if v["successful"] != true || !data["items"].is_array() {
        return Err(REFUSED);
    }
    Ok(data.clone())
}
// Meetings can still use the events already seen. Chat needs a complete range.
pub(super) async fn events(s: &Service, id: &str, start: i64, end: i64) -> Result<(Value, bool)> {
    let c = cloud(s);
    let time = |ms: i64| {
        jiff::Timestamp::from_second(ms.div_euclid(1000))
            .map(|v| v.to_string())
            .map_err(|_| REFUSED)
    };
    // Google ignores milliseconds and timeMax is exclusive.
    let mut args = json!({"calendarId":"primary","timeMin":time(start)?,
        "timeMax":time(end.saturating_add(999))?,"singleEvents":true,"maxResults":250});
    let initial = choices(s).ok_or(STALE)?;
    if account(&initial, GOOGLE) != Some(id) {
        return Err(STALE);
    }
    let mut data = rows(&c, id, "EVENTS_LIST", args.clone()).await?;
    for _ in 1..4 {
        let Some(token) = data["nextPageToken"].as_str().filter(|t| !t.is_empty()) else {
            return Ok((data, true));
        };
        if choices(s).ok_or(STALE)?.get(GOOGLE) != initial.get(GOOGLE) {
            return Err(STALE);
        }
        args["pageToken"] = json!(token);
        let Ok(mut page) = rows(&c, id, "EVENTS_LIST", args.clone()).await else {
            return Ok((data, false));
        };
        // rows validates both arrays.
        data["items"]
            .as_array_mut()
            .unwrap()
            .append(page["items"].as_array_mut().unwrap());
        data["nextPageToken"] = page["nextPageToken"].take();
    }
    let complete = data["nextPageToken"].as_str().is_none_or(str::is_empty);
    Ok((data, complete))
}
#[derive(Deserialize)]
pub(in crate::desktop_chat::meetings) struct Request {
    toolkit: String,
    attempt: Option<String>,
    card: Option<String>,
    shown: Option<Choice>,
    #[serde(default)]
    cancel: bool,
    #[serde(default)]
    relink: bool,
}
fn state(choice: Option<&Choice>) -> Value {
    json!({"choice":choice,"state":match choice{None=>"unchecked",Some(c) if c.id.is_some()=>"on",_=>"off"}})
}
fn attempt<'a>(map: &'a mut HashMap<String, Attempt>, b: &Request) -> Result<&'a mut Attempt> {
    map.get_mut(&b.toolkit)
        .filter(|a| Some(&a.client) == b.attempt.as_ref() && a.at.elapsed() < LIMIT)
        .ok_or(EXPIRED)
}
fn valid_url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str() == Some("connect.composio.dev")
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && u.path().starts_with("/link/")
            && u.path().len() > 6
    })
}
async fn verify(s: &Service, b: &Request, target: Option<String>) -> Result<Value> {
    let current = || {
        let mut map = s.calendar.links.attempts.lock().map_err(|_| EXPIRED)?;
        attempt(&mut map, b)?;
        if choices(s).ok_or(STALE)?.get(&b.toolkit) != b.shown.as_ref() {
            return Err(STALE);
        }
        Ok(())
    };
    current()?;
    if b.toolkit == MAC {
        if s.calendar.request_access().await != Ok(Authorization::FullAccess) {
            return Err(REFUSED);
        }
        current()?;
        return match s.calendar.access().await {
            Ok((Authorization::FullAccess, _)) => Ok(json!({"id":MAC})),
            _ => Err(REFUSED),
        };
    }
    let c = cloud(s);
    let get = |route: &str| c.json(c.http.get(format!("{}/{route}", c.base)));
    let list = if c.owner == "local" {
        let cfg = local_config(&c)?;
        let id = cfg
            .connected_accounts
            .get(GOOGLE)
            .filter(|v| !v.is_empty())
            .ok_or(Failure("signedOut"))?;
        json!({"items":[{"id":id,"status":"ACTIVE","toolkit":{"slug":GOOGLE}}]})
    } else {
        get("connected_accounts").await.map_err(|_| OFFLINE)?
    };
    current()?;
    let mut accounts = list["items"].as_array().ok_or(REFUSED)?.iter().filter(|v| {
        v["toolkit"]["slug"]
            .as_str()
            .is_some_and(|k| k.eq_ignore_ascii_case(GOOGLE))
    });
    let active = |v: &Value| v["status"] == "ACTIVE";
    let id = if let Some(id) = target {
        match accounts.find(|v| v["id"] == id) {
            Some(v) if active(v) => Some(id),
            Some(v) if v["status"] == "FAILED" => return Err(REFUSED),
            Some(v) if v["status"] == "EXPIRED" => return Err(EXPIRED),
            _ => return Ok(json!({"state":"pending"})),
        }
    } else if b.relink && c.owner != "local" {
        None
    } else {
        accounts
            .find(|v| active(v) && v["id"].as_str().is_some_and(|i| !i.is_empty()))
            .and_then(|v| v["id"].as_str().map(String::from))
    };
    if let Some(id) = id {
        let proof = rows(&c, &id, "LIST_CALENDARS", json!({})).await?;
        let primary = proof["items"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["primary"] == true));
        return Ok(
            json!({"id":id,"name":primary.and_then(|v|v["id"].as_str()).filter(|s|valid_email(s))}),
        );
    }
    let configs = get("auth_configs?toolkit_slug=googlecalendar")
        .await
        .map_err(|_| OFFLINE)?;
    let auth = configs["items"][0]["id"]
        .as_str()
        .filter(|i| !i.is_empty())
        .ok_or(REFUSED)?;
    current()?;
    let link = c
        .json(
            c.http
                .post(format!("{}/connected_accounts/link", c.base))
                .json(&json!({"auth_config_id":auth})),
        )
        .await
        .map_err(|_| OFFLINE)?;
    let url = link["redirect_url"]
        .as_str()
        .filter(|u| valid_url(u))
        .ok_or(REFUSED)?;
    let id = link["connected_account_id"]
        .as_str()
        .filter(|i| !i.is_empty())
        .ok_or(REFUSED)?;
    Ok(json!({"state":"pending","target":id,"url":url}))
}
async fn handle(s: &Service, action: &str, b: &Request) -> Result<Value> {
    let k = &b.toolkit;
    if !matches!(k.as_str(), MAC | GOOGLE) {
        return Err(REFUSED);
    }
    let lock = || s.calendar.links.attempts.lock().map_err(|_| EXPIRED);
    let (target, remaining) = {
        let mut map = lock()?;
        let mut data = choices(s).ok_or(Failure("storage"))?;
        if b.cancel {
            attempt(&mut map, b)?;
            map.remove(k);
            return Ok(state(data.get(k)));
        }
        if action == "check" && b.attempt.is_none() {
            return Ok(state(data.get(k)));
        }
        if matches!(action, "connect" | "check")
            && let Ok(a) = attempt(&mut map, b)
            && let Some(done) = &a.done
            && done["choice"] == json!(data.get(k))
        {
            return Ok(done.clone());
        }
        if data.get(k) != b.shown.as_ref() {
            return Ok(
                json!({"reason":"changed","choice":data.get(k),"state":state(data.get(k))["state"]}),
            );
        }
        if action == "disconnect" {
            data.insert(
                k.clone(),
                Choice {
                    id: None,
                    generation: Uuid::new_v4(),
                    name: None,
                },
            );
            write(&path(s), &data)?;
            map.remove(k);
            return Ok(state(data.get(k)));
        }
        if action == "connect" {
            let client = b.attempt.clone().filter(|i| !i.is_empty()).ok_or(EXPIRED)?;
            if map.get(k).is_none_or(|a| a.client != client) {
                map.insert(
                    k.clone(),
                    Attempt {
                        client,
                        at: Instant::now(),
                        target: None,
                        done: None,
                        card: b.card.clone(),
                        busy: false,
                    },
                );
            }
        } else if action != "check" {
            return Err(EXPIRED);
        }
        let a = attempt(&mut map, b)?;
        if a.busy {
            return Ok(json!({"state":"pending"}));
        }
        a.busy = true;
        (a.target.clone(), LIMIT.saturating_sub(a.at.elapsed()))
    };
    let result = tokio::time::timeout(remaining.min(Duration::from_secs(25)), verify(s, b, target))
        .await
        .unwrap_or(Err(OFFLINE));
    let mut map = lock()?;
    let a = attempt(&mut map, b)?;
    a.busy = false;
    let v = result?;
    if v["state"] == "pending" {
        if let Some(id) = v["target"].as_str() {
            a.target = Some(id.into())
        }
        return Ok(v);
    }
    let mut data = choices(s).ok_or(STALE)?;
    if data.get(k) != b.shown.as_ref() {
        return Err(STALE);
    }
    data.insert(
        k.clone(),
        Choice {
            id: Some(v["id"].as_str().ok_or(REFUSED)?.into()),
            generation: Uuid::new_v4(),
            name: v["name"].as_str().map(String::from),
        },
    );
    write(&path(s), &data)?;
    let answer = state(data.get(k));
    a.done = Some(answer.clone());
    a.at = Instant::now();
    Ok(answer)
}
pub(in crate::desktop_chat::meetings) async fn route(
    State(s): State<MeetingsApp>,
    Path(action): Path<String>,
    phone: Option<Extension<FromPhone>>,
    Json(b): Json<Request>,
) -> Result<Json<Value>> {
    if phone.is_some() {
        return Err(Failure("only on this Mac"));
    }
    Ok(Json(
        handle(&s.chat, &action, &b)
            .await
            .unwrap_or_else(|e| json!({"reason":e.0})),
    ))
}
pub(in crate::desktop_chat) fn completed(s: &Service, key: &str) -> bool {
    s.calendar.links.attempts.lock().is_ok_and(|m| {
        m.values()
            .any(|a| a.card.as_deref() == Some(key) && a.done.is_some() && a.at.elapsed() < LIMIT)
    })
}

fn google(mut data: Value, start: i64) -> Vec<Item> {
    let mut out = vec![];
    for e in data["items"].as_array_mut().into_iter().flatten() {
        let date = e["start"]["date"].as_str().unwrap_or("").to_owned();
        if !date.is_empty() {
            if date.parse::<jiff::civil::Date>().is_err() {
                continue;
            }
            e["start"]["dateTime"] = json!(
                jiff::Timestamp::from_millisecond(start)
                    .unwrap()
                    .to_string()
            );
            e["end"]["dateTime"] = e["start"]["dateTime"].clone();
        }
        let Some(mut row) = google_events(&json!({"items":[e]})).pop() else {
            continue;
        };
        let status = e["attendees"]
            .as_array()
            .and_then(|a| a.iter().find(|p| p["self"] == true))
            .and_then(|p| p["responseStatus"].as_str());
        let known = matches!(status, Some("accepted" | "tentative"))
            || (status != Some("needsAction") && e["organizer"]["self"] == true);
        row.reference = json!({"date":date,"endAt":row.reference["endAt"],"uid":e["iCalUID"],"response":if known{"accepted"}else{"unknown"}});
        out.push(row);
    }
    out
}
fn merge(mut local: Vec<Item>, google: Vec<Item>) -> Vec<Item> {
    let mut available: Vec<_> = local.iter_mut().collect();
    let mut extra = vec![];
    for g in google {
        let uid = g.reference["uid"].as_str().filter(|id| !id.is_empty());
        let same = available.iter().position(|m| {
            let date = g.reference["date"].as_str().unwrap_or("");
            (if date.is_empty() {
                m.at == g.at
            } else {
                m.reference["date"] == date
            }) && ((!g.id.is_empty() && g.id == m.id)
                || uid.is_some_and(|id| m.reference["uid"] == id))
        });
        if let Some(i) = same {
            let row = available.swap_remove(i);
            if row.reference["response"] != "declined" && g.reference["response"] != "accepted" {
                *row = g
            }
        } else {
            extra.push(g)
        }
    }
    local.extend(extra);
    local.retain(|m| m.reference["response"] != "declined");
    local
}
pub(in crate::desktop_chat) async fn chat(
    s: &Service,
    data: &Choices,
    start: i64,
    end: i64,
) -> (Vec<Item>, Vec<&'static str>) {
    let local = async {
        if account(data, MAC).is_none() {
            return Some(vec![]);
        }
        tokio::task::spawn_blocking(move || arca_connectors::Calendar.for_meeting(start, end))
            .await
            .ok()?
            .ok()
    };
    let remote = async {
        let Some(id) = account(data, GOOGLE) else {
            return Some(vec![]);
        };
        let (data, complete) = events(s, id, start, end).await.ok()?;
        complete.then(|| google(data, start))
    };
    both(local, remote, Duration::from_secs(8)).await
}
async fn both(
    local: impl Future<Output = Option<Vec<Item>>>,
    remote: impl Future<Output = Option<Vec<Item>>>,
    wait: Duration,
) -> (Vec<Item>, Vec<&'static str>) {
    let deadline = tokio::time::Instant::now() + wait;
    let (mac, google) = tokio::join!(
        tokio::time::timeout_at(deadline, local),
        tokio::time::timeout_at(deadline, remote)
    );
    let mut missing = vec![];
    let mut take = |r: std::result::Result<Option<Vec<Item>>, tokio::time::error::Elapsed>,
                    name| {
        r.ok().flatten().unwrap_or_else(|| {
            missing.push(name);
            vec![]
        })
    };
    (
        merge(take(mac, "Mac Calendar"), take(google, "Google Calendar")),
        missing,
    )
}

#[cfg(test)]
pub(in crate::desktop_chat) use tests::fixture_connection;
#[cfg(test)]
pub(in crate::desktop_chat) use tests::held_connection;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_chat::meetings::tests::service_with;
    use axum::{
        Router,
        routing::{get, post},
    };
    use tokio::sync::Notify;
    fn service(dir: &FsPath) -> MeetingsApp {
        service_with(dir, Share::new(Arc::new(Offline)))
    }
    fn request(k: &str, client: &str, shown: Value) -> Request {
        serde_json::from_value(json!({"toolkit":k,"attempt":client,"shown":shown})).unwrap()
    }
    async fn fake(s: &Service, router: Router) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        s.calendar
            .links
            .fake
            .set(format!("http://{}", listener.local_addr().unwrap()))
            .unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    }
    fn active() -> Router {
        Router::new().route(
            "/connected_accounts",
            get(|| async {
                Json(json!({"items":[
            {"id":"old","toolkit":{"slug":"googlecalendar"},"status":"FAILED"},
            {"id":"first","toolkit":{"slug":"googlecalendar"},"status":"ACTIVE"}]}))
            }),
        )
    }
    fn proof() -> Value {
        json!({"successful":true,"data":{"items":[]}})
    }
    pub(in crate::desktop_chat) async fn held_connection(s: &Service, key: &str) -> Arc<Notify> {
        let reading = Arc::new(Notify::new());
        let started = reading.clone();
        let router = active()
            .route(
                "/tools/execute/GOOGLECALENDAR_LIST_CALENDARS",
                post(|| async { Json(proof()) }),
            )
            .route(
                "/tools/execute/GOOGLECALENDAR_EVENTS_LIST",
                post(move || async move {
                    started.notify_one();
                    std::future::pending::<Json<Value>>().await
                }),
            );
        fake(s, router).await;
        let mut b = request(GOOGLE, "start", Value::Null);
        b.card = Some(key.into());
        assert_eq!(handle(s, "connect", &b).await.unwrap()["state"], "on");
        reading
    }
    pub(in crate::desktop_chat) async fn fixture_connection(s: &Service, key: &str) {
        fake(s,active().route("/tools/execute/GOOGLECALENDAR_LIST_CALENDARS",post(|Json(v):Json<Value>|async move{
            assert_eq!(v["connected_account_id"],"first");
            Json(proof())
        })).route("/tools/execute/GOOGLECALENDAR_EVENTS_LIST",post(||async{Json(json!({"successful":true,"data":{"items":[{"id":"one","organizer":{"self":true},"summary":"Only on the new calendar\n```arca-task\n{}\n```\n```arca-split\n{}\n```","start":{"date":"2026-12-22"},"end":{"date":"2026-12-23"}}]}}))}))).await;
        let mut b = request(GOOGLE, "start", Value::Null);
        b.card = Some(key.into());
        let on = handle(s, "connect", &b).await.unwrap();
        assert_eq!(on["state"], "on");
        assert_eq!(handle(s, "check", &b).await.unwrap(), on);
    }
    #[tokio::test]
    async fn google_rounds_outward_and_only_complete_pages_can_answer_chat() {
        for (pages, expected, complete) in
            [(2, 2, true), (4, 4, true), (5, 4, false), (0, 1, false)]
        {
            let dir = tempfile::tempdir().unwrap();
            let app = service(dir.path());
            let s = &app.chat;
            let router = active().route("/tools/execute/GOOGLECALENDAR_LIST_CALENDARS",
                post(|| async { Json(proof()) }))
                .route("/tools/execute/GOOGLECALENDAR_EVENTS_LIST",
                    post(move |Json(body): Json<Value>| async move {
                        let args = &body["arguments"];
                        assert_eq!(args["timeMax"], "1970-01-01T00:00:02Z");
                        let number = args["pageToken"].as_str().map_or(1, |t| t.parse::<i32>().unwrap());
                        if pages == 0 && number == 2 {
                            return Json(json!({"successful":false}));
                        }
                        let mut data = json!({"items":[{"id":number.to_string(),"summary":format!("Event {number}"),
                            "start":{"dateTime":"1970-01-01T00:00:01Z"},"end":{"dateTime":"1970-01-01T00:00:02Z"}}]});
                        if number != pages {
                            data["nextPageToken"] = json!((number+1).to_string());
                        }
                        Json(json!({"successful":true,"data":data}))
                    }));
            fake(s, router).await;
            handle(s, "connect", &request(GOOGLE, "start", Value::Null))
                .await
                .unwrap();
            let (data, done) = events(s, "first", 0, 1001).await.unwrap();
            assert_eq!(done, complete);
            assert_eq!(google_events(&data).len(), expected);
            let (items, missing) = chat(s, &choices(s).unwrap(), 0, 1001).await;
            if complete {
                assert_eq!(items.len(), expected);
                assert!(missing.is_empty());
            } else {
                assert_eq!(missing, ["Google Calendar"]);
            }
        }
    }
    #[tokio::test]
    async fn existing_link_needs_click_and_real_read_then_offline_disconnect_checks_generation() {
        let dir = tempfile::tempdir().unwrap();
        let app = service(dir.path());
        let s = &app.chat;
        let mut b = request(GOOGLE, "new", Value::Null);
        b.attempt = None;
        assert_eq!(handle(s, "check", &b).await.unwrap()["state"], "unchecked");
        assert!(!path(s).exists());
        fixture_connection(s, "card").await;
        assert!(completed(s, "card") && !completed(s, "other"));
        let old = json!(choices(s).unwrap()[GOOGLE]);
        let shown = request(GOOGLE, "start", old);
        let off = handle(s, "disconnect", &shown).await.unwrap();
        assert_eq!(off["state"], "off");
        assert!(!completed(s, "card"));
        let new = handle(
            s,
            "connect",
            &request(GOOGLE, "another", off["choice"].clone()),
        )
        .await
        .unwrap();
        assert_eq!(new["choice"]["id"], "first");
        assert_ne!(new["choice"]["generation"], off["choice"]["generation"]);
        assert_eq!(
            handle(s, "disconnect", &shown).await.unwrap()["reason"],
            "changed"
        );
        assert_eq!(json!(choices(s).unwrap()[GOOGLE]), new["choice"]);
    }
    #[tokio::test]
    async fn refused_proof_does_not_write_and_can_be_disconnected() {
        let dir = tempfile::tempdir().unwrap();
        let app = service(dir.path());
        let s = &app.chat;
        fake(
            s,
            active().route(
                "/tools/execute/GOOGLECALENDAR_LIST_CALENDARS",
                post(|| async { Json(json!({"successful":true,"data":{}})) }),
            ),
        )
        .await;
        let b = request(GOOGLE, "first", Value::Null);
        assert_eq!(handle(s, "connect", &b).await.unwrap_err().0, "refused");
        assert!(!path(s).exists());
        let off = handle(s, "disconnect", &b).await.unwrap();
        assert_eq!(off["state"], "off");
        let again = request(GOOGLE, "retry", off["choice"].clone());
        assert!(handle(s, "connect", &again).await.is_err());
        assert_eq!(state(choices(s).unwrap().get(GOOGLE)), off);
    }
    #[tokio::test]
    async fn offline_first_start_and_missing_settings_do_not_change_meetings() {
        let dir = tempfile::tempdir().unwrap();
        let app = service(dir.path());
        let s = &app.chat;
        fake(s, Router::new()).await;
        let b = request(GOOGLE, "first", Value::Null);
        assert_eq!(handle(s, "connect", &b).await.unwrap_err().0, "offline");
        assert!(!path(s).exists());
        let c = choices(s).unwrap();
        assert!(enabled(&c, MAC) && enabled(&c, GOOGLE));
        assert!(account(&c, MAC).is_none() && account(&c, GOOGLE).is_none());
        assert_eq!(handle(s, "disconnect", &b).await.unwrap()["state"], "off");
        assert!(!enabled(&choices(s).unwrap(), GOOGLE));
    }
    #[tokio::test]
    async fn pending_link_ignores_other_active_until_new_id_works() {
        let dir = tempfile::tempdir().unwrap();
        let app = service(dir.path());
        let s = &app.chat;
        let active = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ready = active.clone();
        fake(s,Router::new().route("/connected_accounts",get(move||{
            let status=if ready.load(std::sync::atomic::Ordering::SeqCst){"ACTIVE"}else{"INITIATED"};
            async move{Json(json!({"items":[{"id":"other","toolkit":{"slug":"googlecalendar"},"status":"ACTIVE"},{"id":"new","toolkit":{"slug":"googlecalendar"},"status":status}]}))}
        })).route("/auth_configs",get(||async{Json(json!({"items":[{"id":"config"}]}))}))
        .route("/connected_accounts/link",post(||async{Json(json!({"redirect_url":"https://connect.composio.dev/link/new","connected_account_id":"new"}))}))
        .route("/tools/execute/GOOGLECALENDAR_LIST_CALENDARS",post(|Json(body):Json<Value>|async move{assert_eq!(body["connected_account_id"],"new");Json(proof())}))).await;
        let mut b = request(GOOGLE, "one", Value::Null);
        b.relink = true;
        assert_eq!(handle(s, "connect", &b).await.unwrap()["state"], "pending");
        assert_eq!(handle(s, "check", &b).await.unwrap()["state"], "pending");
        assert!(!path(s).exists());
        active.store(true, std::sync::atomic::Ordering::SeqCst);
        let done = handle(s, "check", &b).await.unwrap();
        assert_eq!(done["choice"]["id"], "new");
        assert_eq!(handle(s, "check", &b).await.unwrap(), done);
    }
    #[tokio::test]
    async fn disconnect_while_proof_is_held_cannot_commit_late_result() {
        let dir = tempfile::tempdir().unwrap();
        let app = service(dir.path());
        let s = &app.chat;
        let held = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (h, r) = (held.clone(), release.clone());
        fake(
            s,
            active().route(
                "/tools/execute/GOOGLECALENDAR_LIST_CALENDARS",
                post(move || {
                    let (h, r) = (h.clone(), r.clone());
                    async move {
                        h.notify_one();
                        r.notified().await;
                        Json(proof())
                    }
                }),
            ),
        )
        .await;
        let b = request(GOOGLE, "first", Value::Null);
        let (late, ()) = tokio::join!(handle(s, "connect", &b), async {
            held.notified().await;
            assert_eq!(handle(s, "check", &b).await.unwrap()["state"], "pending");
            handle(s, "disconnect", &request(GOOGLE, "stop", Value::Null))
                .await
                .unwrap();
            release.notify_one();
        });
        assert!(late.is_err());
        assert!(!enabled(&choices(s).unwrap(), GOOGLE));
    }
    #[test]
    fn sign_in_is_only_the_known_https_link() {
        assert!(valid_url("https://connect.composio.dev/link/test"));
        for bad in [
            "http://connect.composio.dev/link/test",
            "https://user@connect.composio.dev/link/test",
            "https://connect.composio.dev:9000/link/test",
            "https://connect.composio.dev.other/link/test",
            "https://connect.composio.dev/other",
            "javascript:void(0)",
        ] {
            assert!(!valid_url(bad))
        }
    }

    #[tokio::test]
    async fn disconnect_while_owner_reply_is_held_drops_guests_before_save_and_dispatch() {
        use crate::desktop_chat::meetings::{participants::Context, tests::fixture};
        struct Held(Notify, Notify);
        #[async_trait]
        impl Connections for Held {
            fn connected(&self, k: &str) -> bool {
                k == "GMAIL"
            }
            fn account(&self, k: &str) -> Option<String> {
                self.connected(k).then(|| "held-gmail".into())
            }
            async fn tool(
                &self,
                _: &str,
                slug: &str,
                _: Value,
            ) -> std::result::Result<Value, ToolError> {
                assert_eq!(slug, "GMAIL_GET_PROFILE");
                self.0.notify_one();
                self.1.notified().await;
                Ok(json!({"emailAddress":"owner@example.com"}))
            }
            async fn calendar(&self, start: i64, _: i64) -> Vec<Item> {
                let mut item = row("one", "uid");
                item.account = "mac".into();
                item.at = start;
                item.reference = json!({"endAt":start+1800000});
                item.participants = vec![json!({"name":"Guest","email":"guest@example.com"})];
                vec![item]
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let held = Arc::new(Held(Notify::new(), Notify::new()));
        let app = service_with(dir.path(), Share::new(held.clone()));
        let mut m = fixture(&app);
        m.notes = None;
        m.participants = None;
        m.recording_window = Some(arca_audio::RecordingWindow {
            started_at_ms: m.created_at - 1800000,
            ended_at_ms: m.created_at,
        });
        let stamp = invited(&app, &m).await.unwrap();
        assert_eq!(stamp["source"], MAC);
        validate(&app.chat, &stamp).unwrap();
        let (result, ()) = tokio::join!(Context::load(&app, &m), async {
            held.0.notified().await;
            handle(&app.chat, "disconnect", &request(MAC, "stop", Value::Null))
                .await
                .unwrap();
            held.1.notify_one();
        });
        let context = result.unwrap();
        assert!(context.prompt().is_empty());
        context.collect(&mut m, vec![]);
        app.save(&m).unwrap();
        assert!(app.get(m.id).unwrap().participants.unwrap().is_empty());
        assert!(validate(&app.chat, &stamp).is_err());
        assert!(invited(&app, &m).await.is_none());
    }
    #[tokio::test]
    async fn signed_out_mac_can_turn_calendar_back_on_after_restart() {
        use crate::desktop_chat::calendar::*;
        struct Local;
        impl CalendarProvider for Local {
            fn request_access(&self) -> ProviderResult<Authorization> {
                Ok(Authorization::FullAccess)
            }
            fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
                Ok((Authorization::FullAccess, vec![]))
            }
            fn write(&self, _: &WriteDraft) -> ProviderResult<Written> {
                unreachable!()
            }
            fn find(&self, _: &WriteDraft) -> ProviderResult<Option<String>> {
                unreachable!()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let mut app = service(dir.path());
        let s = Arc::get_mut(&mut Arc::get_mut(&mut app).unwrap().chat).unwrap();
        assert_eq!(s.owner, "local");
        let off = handle(s, "disconnect", &request(MAC, "stop", Value::Null))
            .await
            .unwrap();
        s.calendar = Calendar::with_provider(Arc::new(Local), dir.path().join("writes"));
        let b = request(MAC, "enable", off["choice"].clone());
        assert_eq!(handle(s, "connect", &b).await.unwrap()["state"], "on");
        s.calendar = Calendar::with_provider(Arc::new(Local), dir.path().join("writes"));
        assert_eq!(account(&choices(s).unwrap(), MAC), Some(MAC));
    }
    #[test]
    fn unknown_pending_declined_and_organizer_statuses_are_distinct() {
        for (status, owner, expected) in [
            ("declined", false, None),
            ("unknown", false, Some("unknown")),
            ("unknown", true, Some("accepted")),
            ("needsAction", true, Some("unknown")),
            ("tentative", false, Some("accepted")),
        ] {
            let items = google(
                json!({"items":[{"summary":"hidden","organizer":{"self":owner},"attendees":[{"self":true,"responseStatus":status}],"start":{"date":"2027-01-01"},"end":{"date":"2027-01-02"}}]}),
                0,
            );
            assert_eq!(
                items
                    .first()
                    .map(|i| i.reference["response"].as_str().unwrap()),
                expected
            );
        }
    }
    fn row(id: &str, uid: &str) -> Item {
        google(json!({"items":[{"id":id,"iCalUID":uid,"organizer":{"self":true},"summary":"Sync","start":{"date":"2027-01-01"},"end":{"date":"2027-01-02"}}]}),0).pop().unwrap()
    }
    #[test]
    fn two_in_one_source_stay_two_and_only_cross_source_identifiers_merge() {
        let rows = merge(
            vec![row("one", "uid"), row("two", "uid")],
            vec![row("google", "uid"), row("g2", ""), row("g3", "")],
        );
        assert_eq!(rows.len(), 4);
        assert_eq!(merge(vec![row("id", "")], vec![row("id", "")]).len(), 1);
        assert_eq!(merge(vec![row("", "")], vec![row("", "")]).len(), 2);
        assert_eq!(rows[0].reference["date"], "2027-01-01");
        let mut declined = row("id", "uid");
        declined.reference["response"] = json!("declined");
        let mut pending = row("google", "uid");
        pending.reference["response"] = json!("unknown");
        assert!(merge(vec![declined], vec![pending]).is_empty());
    }
    #[tokio::test]
    async fn partial_deadline_keeps_either_fast_calendar() {
        let (items, missing) = both(
            async { Some(vec![row("local", "")]) },
            std::future::pending(),
            Duration::ZERO,
        )
        .await;
        assert_eq!(items.len(), 1);
        assert_eq!(missing, ["Google Calendar"]);
        let (items, missing) = both(
            std::future::pending(),
            async { Some(vec![row("remote", "")]) },
            Duration::ZERO,
        )
        .await;
        assert_eq!(items.len(), 1);
        assert_eq!(missing, ["Mac Calendar"]);
    }
}
