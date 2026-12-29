//! Slack, through the Composio connection the person already made (`~/.arca/connections.json`).
//! Only the person's own messages and the ones sent to them are searched. Messages come down to
//! this Mac, are grouped into one document per conversation and day, and never go anywhere else.

use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, time::Duration};

const PAGES: usize = 5;
const PER_PAGE: u32 = 100;
const QUERIES: [&str; 2] = ["from:me", "to:me"];

pub struct Config {
    key: String,
    user: String,
    base: String,
    /// The connected Slack account id, when `connections.json` already names one.
    known_account: Option<String>,
}

pub enum State {
    /// A Slack account is connected through Composio.
    Ready(Account),
    /// Composio is configured but Slack is not connected yet.
    Connect(Config),
    /// No Composio key on this Mac: nothing Arca could connect with.
    Unavailable,
}
pub struct Account {
    cfg: Config,
    id: String,
}

/// One Slack message, as a search match.
#[derive(Debug, PartialEq, Clone)]
pub struct Message {
    pub channel: String,
    pub author: String,
    pub text: String,
    /// Seconds since the epoch, from Slack's `ts`.
    pub at: i64,
}

/// The Composio API. Only a loopback address may replace it (tests and local checks), so a stray
/// environment variable can never send the API key somewhere else.
fn base() -> String {
    std::env::var("ARCA_COMPOSIO_BASE")
        .ok()
        .filter(|b| b.starts_with("http://127.0.0.1:") || b.starts_with("http://localhost:"))
        .unwrap_or_else(|| "https://backend.composio.dev/api/v3".into())
}

/// Accounts the person disconnected in Settings → Connections: never read again. The list lives in
/// the profile folder and is written by the connection card.
pub fn ignored(state: &Path) -> Vec<String> {
    std::fs::read(state.join("connections-ignored.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn config(home: &Path) -> Option<Config> {
    let j: Value =
        serde_json::from_slice(&std::fs::read(home.join(".arca/connections.json")).ok()?).ok()?;
    let key = j["composioApiKey"]
        .as_str()
        .filter(|k| !k.is_empty())?
        .to_owned();
    let user = j["userId"].as_str().filter(|k| !k.is_empty())?.to_owned();
    Some(Config {
        key,
        user,
        base: base(),
        known_account: j["connectedAccounts"]["SLACK"]
            .as_str()
            .filter(|a| !a.is_empty())
            .map(str::to_owned),
    })
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .ok()
}

impl Config {
    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Option<Value> {
        let url = url::Url::parse_with_params(&format!("{}/{path}", self.base), query).ok()?;
        let r = client()?
            .get(url)
            .header("x-api-key", &self.key)
            .send()
            .await
            .ok()?;
        r.status().is_success().then_some(())?;
        r.json().await.ok()
    }
    async fn post(&self, path: &str, body: &Value) -> Option<Value> {
        let r = client()?
            .post(format!("{}/{path}", self.base))
            .header("x-api-key", &self.key)
            .json(body)
            .send()
            .await
            .ok()?;
        r.status().is_success().then_some(())?;
        r.json().await.ok()
    }
}

/// Whether Slack is connected, asking Composio for the active accounts and falling back to the
/// account `connections.json` names when Composio cannot be reached.
pub async fn state(home: &Path, ignored: &[String]) -> State {
    let Some(mut cfg) = config(home) else {
        return State::Unavailable;
    };
    cfg.known_account = cfg.known_account.filter(|id| !ignored.contains(id));
    if let Some(list) = cfg
        .get("connected_accounts", &[("user_ids", cfg.user.as_str())])
        .await
        && let Some(id) = active_slack(&list, ignored)
    {
        return State::Ready(Account { cfg, id });
    }
    match cfg.known_account.clone() {
        Some(id) => State::Ready(Account { cfg, id }),
        None => State::Connect(cfg),
    }
}

pub fn active_slack(list: &Value, ignored: &[String]) -> Option<String> {
    list["items"].as_array()?.iter().find_map(|i| {
        if i["id"]
            .as_str()
            .is_some_and(|id| ignored.iter().any(|known| known == id))
        {
            return None;
        }
        let ok = i["status"].as_str()?.eq_ignore_ascii_case("ACTIVE");
        let slack = i["toolkit"]["slug"].as_str()?.eq_ignore_ascii_case("slack");
        (ok && slack)
            .then(|| i["id"].as_str().map(str::to_owned))
            .flatten()
    })
}

/// The OAuth page to open so the person can connect Slack.
pub async fn connect_url(cfg: &Config) -> Option<String> {
    let configs = cfg
        .get("auth_configs", &[("toolkit_slug", "slack")])
        .await?;
    let auth = configs["items"].get(0)?["id"].as_str()?;
    let link = cfg
        .post(
            "connected_accounts/link",
            &json!({"auth_config_id": auth, "user_id": cfg.user}),
        )
        .await?;
    link["redirect_url"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned)
}

pub fn matches(reply: &Value) -> Vec<Value> {
    reply["data"]["messages"]["matches"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

pub fn message(m: &Value) -> Option<Message> {
    let text = m["text"].as_str()?.trim();
    let at = m["ts"].as_str()?.split('.').next()?.parse::<i64>().ok()?;
    if text.is_empty() {
        return None;
    }
    Some(Message {
        channel: m["channel"]["name"].as_str().unwrap_or("direct").to_owned(),
        author: m["username"]
            .as_str()
            .or_else(|| m["user"].as_str())
            .unwrap_or("someone")
            .to_owned(),
        text: text.to_owned(),
        at,
    })
}

impl Account {
    /// The person's recent messages and DMs (up to PAGES × PER_PAGE per query), oldest first.
    pub async fn messages(&self) -> Result<Vec<Message>, &'static str> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        let mut reached = false;
        for q in QUERIES {
            for page in 1..=PAGES {
                let args = json!({"query": q, "count": PER_PAGE, "page": page, "sort": "timestamp", "sort_dir": "desc"});
                let reply = self
                    .cfg
                    .post(
                        "tools/execute/SLACK_SEARCH_MESSAGES",
                        &json!({"connected_account_id": self.id, "user_id": self.cfg.user, "arguments": args}),
                    )
                    .await
                    .ok_or("slack")?;
                if reply["successful"] == false {
                    return Err("slack");
                }
                reached = true;
                let found = matches(&reply);
                let last = found.len() < PER_PAGE as usize;
                for m in found.iter().filter_map(message) {
                    if seen.insert((m.channel.clone(), m.at, m.text.clone())) {
                        out.push(m);
                    }
                }
                if last {
                    break;
                }
            }
        }
        if !reached {
            return Err("slack");
        }
        out.sort_by_key(|m| m.at);
        Ok(out)
    }
}

/// One document per conversation and day: `(#channel · 2026-12-01, text, last message time in ms)`.
pub fn group(messages: &[Message]) -> Vec<(String, String, i64)> {
    let mut days: BTreeMap<(String, String), (Vec<String>, i64)> = BTreeMap::new();
    for m in messages {
        let day = time::OffsetDateTime::from_unix_timestamp(m.at)
            .ok()
            .map(|t| t.date().to_string())
            .unwrap_or_default();
        let e = days.entry((m.channel.clone(), day)).or_default();
        e.0.push(format!("{}: {}", m.author, m.text));
        e.1 = e.1.max(m.at * 1000);
    }
    days.into_iter()
        .map(|((channel, day), (lines, at))| (format!("#{channel} · {day}"), lines.join("\n"), at))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        routing::{get, post},
    };

    #[test]
    fn messages_are_read_from_search_matches_and_grouped_by_conversation_and_day() {
        let reply = json!({"successful": true, "data": {"messages": {"matches": [
            {"text": "Ship the Pilot on Friday", "ts": "1764806400.000100", "username": "hana", "channel": {"name": "pilot"}},
            {"text": "Sounds good", "ts": "1764806460.000200", "user": "U1", "channel": {"name": "pilot"}},
            {"text": "Lunch?", "ts": "1764892800.000300", "username": "hana", "channel": {"name": "pilot"}},
            {"text": "  ", "ts": "1764806400.5", "channel": {"name": "pilot"}}
        ]}}});
        let msgs: Vec<_> = matches(&reply).iter().filter_map(message).collect();
        assert_eq!(msgs.len(), 3, "blank messages are dropped");
        let docs = group(&msgs);
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0].0, "#pilot · 2025-12-04");
        assert!(
            docs[0].1.contains("hana: Ship the Pilot on Friday")
                && docs[0].1.contains("U1: Sounds good")
        );
        assert_eq!(docs[1].0, "#pilot · 2025-12-05");
    }

    #[test]
    fn only_an_active_slack_account_counts_as_connected() {
        let list = json!({"items": [
            {"id": "ca_gmail", "status": "ACTIVE", "toolkit": {"slug": "gmail"}},
            {"id": "ca_old", "status": "EXPIRED", "toolkit": {"slug": "slack"}},
            {"id": "ca_slack", "status": "ACTIVE", "toolkit": {"slug": "slack"}}]});
        assert_eq!(active_slack(&list, &[]).as_deref(), Some("ca_slack"));
        assert!(active_slack(&json!({"items": []}), &[]).is_none());
        // A Slack account the person disconnected here is not used, whatever the provider says.
        assert!(active_slack(&list, &["ca_slack".to_owned()]).is_none());
    }

    #[tokio::test]
    async fn the_composio_flow_lists_accounts_searches_pages_and_builds_a_connect_link() {
        let app = Router::new()
            .route("/connected_accounts", get(|| async { Json(json!({"items": [{"id": "ca_1", "status": "ACTIVE", "toolkit": {"slug": "slack"}}]})) }))
            .route("/auth_configs", get(|| async { Json(json!({"items": [{"id": "ac_1"}]})) }))
            .route("/connected_accounts/link", post(|Json(b): Json<Value>| async move {
                Json(json!({"redirect_url": format!("https://connect.example/{}", b["auth_config_id"].as_str().unwrap())}))
            }))
            .route("/tools/execute/SLACK_SEARCH_MESSAGES", post(|Json(b): Json<Value>| async move {
                assert_eq!(b["connected_account_id"], "ca_1");
                let q = b["arguments"]["query"].as_str().unwrap().to_owned();
                let page = b["arguments"]["page"].as_u64().unwrap();
                let n = if page == 1 { 1 } else { 0 };
                let matches: Vec<_> = (0..n).map(|i| json!({"text": format!("{q} message {i}"), "ts": "1764806400.0001", "username": "me", "channel": {"name": "ops"}})).collect();
                Json(json!({"successful": true, "data": {"messages": {"matches": matches}}}))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let cfg = Config {
            key: "k".into(),
            user: "u".into(),
            base: format!("http://{addr}"),
            known_account: None,
        };
        let url = connect_url(&cfg).await.unwrap();
        assert_eq!(url, "https://connect.example/ac_1");
        let listed = cfg
            .get("connected_accounts", &[("user_ids", "u")])
            .await
            .unwrap();
        let account = Account {
            id: active_slack(&listed, &[]).unwrap(),
            cfg,
        };
        let msgs = account.messages().await.unwrap();
        assert_eq!(
            msgs.len(),
            2,
            "one hit for each query, nothing on page 2: {msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| m.text.starts_with("from:me"))
                && msgs.iter().any(|m| m.text.starts_with("to:me"))
        );
    }

    #[test]
    fn without_a_composio_key_slack_is_unavailable_and_with_one_it_asks_to_connect() {
        let home = tempfile::tempdir().unwrap();
        assert!(config(home.path()).is_none());
        std::fs::create_dir_all(home.path().join(".arca")).unwrap();
        std::fs::write(
            home.path().join(".arca/connections.json"),
            r#"{"userId":"u","composioApiKey":"k","connectedAccounts":{"SLACK":"ca_9"}}"#,
        )
        .unwrap();
        let cfg = config(home.path()).unwrap();
        assert_eq!(cfg.known_account.as_deref(), Some("ca_9"));
        std::fs::write(
            home.path().join(".arca/connections.json"),
            r#"{"userId":"u","composioApiKey":""}"#,
        )
        .unwrap();
        assert!(config(home.path()).is_none());
    }
}
