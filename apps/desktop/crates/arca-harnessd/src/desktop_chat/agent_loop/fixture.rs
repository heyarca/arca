//! A temporary profile for the loop's tests: a scripted engine (`tests/support/loop-engine.py`),
//! a clock the test moves, recordings on disk, and the daemon's own routes.
use super::super::briefing::schedule::{self, Clock, TestClock};
use super::super::briefing::tests_support::{FakeSources, Told, memory_in};
use super::super::*;
use crate::desktop_chat::briefing::events::ArcaMessage;
use std::path::Path as FsPath;

/// 2026-12-22 (Tue) 09:30 in Seoul, half past the morning message.
pub(super) const NOW: i64 = 1_797_899_400_000;
pub(super) const HOUR: i64 = 3_600_000;

pub(super) struct Fixture {
    pub dir: tempfile::TempDir,
    pub s: App,
    pub clock: TestClock,
    pub told: Arc<Told>,
    pub sources: Arc<FakeSources>,
    script: std::sync::Mutex<Value>,
}

/// ChatGPT signed in to Codex: the only subscription in most tests.
pub(super) fn codex() -> Value {
    json!({"instanceId":"codex","driver":"codex","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"chatgpt","subscriptionSharing":true},
        "models":[{"slug":"gpt-6.2-sol","name":"GPT-6.2 Sol","isDefault":true},{"slug":"gpt-6-astra","name":"GPT-6 Astra"}]})
}
/// An API key: every message is billed.
pub(super) fn api_key() -> Value {
    let mut p = codex();
    p["auth"] = json!({"status":"authenticated","type":"apiKey"});
    p["models"][0]["name"] = json!("GPT-6.2 Sol · API");
    p
}
/// Claude through the person's own server.
pub(super) fn own_endpoint() -> Value {
    json!({"instanceId":"claude","driver":"claudeAgent","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"customEndpoint","claudeSubscriptionRoute":"customServer",
            "endpoint":"https://proxy.example"},
        "models":[{"slug":"claude-opus-5-5","name":"Claude Opus 5.5","isDefault":true}]})
}
/// A signed-in subscription of a provider that has no call without tools.
pub(super) fn grok() -> Value {
    json!({"instanceId":"grok","driver":"grok","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"cached_token"},
        "supportedRuntimeModes":["approval-required","auto","full-access"],
        "models":[{"slug":"grok-build","name":"Grok Build","isDefault":true}]})
}

fn service(dir: &FsPath, clock: &TestClock, told: &Arc<Told>, sources: &Arc<FakeSources>) -> App {
    let memory = memory_in(dir);
    let briefing = briefing::Briefing::for_tests(dir, memory.clone(), "local");
    briefing.set_clock(Arc::new(clock.clone()));
    briefing.set_notifier(told.clone());
    briefing.set_sources(sources.clone());
    let s = Arc::new(Service {
        #[cfg(target_os = "macos")]
        share: Default::default(),
        state: dir.to_owned(),
        owner: "local".into(),
        binary: dir.join("engine-bin/t3"),
        git_card_engine: false,
        checkpoint_writes: Default::default(),
        turns: Default::default(),
        engine: Mutex::new(None),
        engine_child: Default::default(),
        idle: Default::default(),
        briefing: briefing.clone(),
        memory,
        voice_sessions: Default::default(),
        calendar: calendar::Calendar::with_provider(
            Arc::new(calendar::tests_support::Refusing),
            dir.join("calendar-writes.json"),
        ),
    });
    briefing.attach(s.clone());
    s
}

impl Fixture {
    /// A profile that has been running since yesterday, with these providers and no chat yet.
    pub fn new(providers: Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("engine-bin");
        std::fs::create_dir(&bin).unwrap();
        let engine = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/loop-engine.py");
        std::fs::copy(engine, bin.join("t3")).unwrap();
        std::fs::write(bin.join("ARCA_TOOLLESS"), "2").unwrap();
        let clock = TestClock::at(NOW);
        let (told, sources) = (
            Arc::new(Told::default()),
            FakeSources::new(Default::default()),
        );
        let s = service(dir.path(), &clock, &told, &sources);
        let f = Self {
            dir,
            s,
            clock,
            told,
            sources,
            script: std::sync::Mutex::new(json!({"providers":providers,"projects":[],"rules":[]})),
        };
        f.settings(|v| v.timezone = "Asia/Seoul".into());
        // This morning is over; it had nothing to say.
        let (today, then) = ("morning:2026-12-22", NOW - HOUR);
        let mut store = f.s.briefing.store.lock().unwrap();
        store.baseline(NOW - 24 * HOUR).unwrap();
        store
            .add_event(today, super::EventKind::Morning, "2026-12-22", then)
            .unwrap();
        store
            .end_events(&[today.into()], "quiet", "nothingNew", then)
            .unwrap();
        drop(store);
        f.write();
        f
    }

    fn write(&self) {
        let mut script = self.script.lock().unwrap().clone();
        script["now"] = json!(self.clock.now_ms());
        let path = self.dir.path().join("fixture.json");
        std::fs::write(path.with_extension("tmp"), script.to_string()).unwrap();
        std::fs::rename(path.with_extension("tmp"), path).unwrap();
    }
    /// What the models answer from now on (see the engine script).
    pub fn rules(&self, rules: Value) {
        self.script.lock().unwrap()["rules"] = rules;
        self.write();
    }
    pub fn set(&self, key: &str, value: Value) {
        self.script.lock().unwrap()[key] = value;
        self.write();
    }
    pub fn at(&self, now: i64) {
        self.clock.set(now);
        self.write();
    }
    pub fn settings(&self, change: impl FnOnce(&mut briefing::BriefingSettings)) {
        let mut store = self.s.briefing.store.lock().unwrap();
        let (revision, mut settings) = store.read_settings(0).unwrap();
        change(&mut settings);
        store.write_settings(revision, &settings, 0).unwrap();
    }

    /// The main chat, on this provider's first model.
    pub async fn main(&self, provider: &str) -> String {
        let providers = self.script.lock().unwrap()["providers"].clone();
        let rows = providers.as_array().unwrap();
        let p = rows.iter().find(|p| p["instanceId"] == provider).unwrap();
        let sel = json!({"provider":provider,"model":p["models"][0]["slug"],"allowMetered":true});
        let sel = serde_json::from_value(sel).unwrap();
        let view = super::open_main(&self.s, sel).await.unwrap();
        view["id"].as_str().unwrap().to_owned()
    }

    /// A finished recording with notes, saved an hour ago.
    pub fn recording(&self, title: &str, more: Value) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut m = json!({"id":id,"createdAt":self.clock.now_ms() - HOUR,"durationMs":25 * 60_000,"phase":"complete",
            "notes":{"title":title,"tldr":"- 견적을 다시 보기로 했다","decisions":[],"promises":[]},"segments":[]});
        for (key, value) in more.as_object().into_iter().flatten() {
            m[key] = value.clone();
        }
        let folder = self.dir.path().join("meetings").join(&id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("meeting.json"), m.to_string()).unwrap();
        id
    }
    /// The same, and the loop has heard of it.
    pub fn recorded(&self, title: &str) -> String {
        let id = self.recording(title, json!({}));
        super::recording_finished(&self.s, id.parse().unwrap(), "notes");
        id
    }

    pub async fn pass(&self) {
        if let Err(e) = super::pass(&self.s).await {
            eprintln!("pass: {}", e.0);
        }
    }
    pub fn messages(&self) -> Vec<ArcaMessage> {
        let main = captain::load(self.dir.path()).main.unwrap_or_default();
        super::main_chat::messages(&self.s, &main)
    }
    pub fn event(&self, id: &str) -> super::Event {
        let store = self.s.briefing.store.lock().unwrap();
        store.event(id).unwrap().expect("the event")
    }

    /// Sends a message in a chat through the daemon's own handler, from the Mac or the phone.
    pub async fn say(&self, chat: &str, text: &str, phone: bool) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut body = json!({"text":text,"messageId":id});
        if !phone {
            let thread = &self.s.detail(chat).await.unwrap()["thread"]["modelSelection"];
            body["selection"] = json!({"provider":thread["instanceId"],"model":thread["model"],"allowMetered":true});
        }
        let sent = turns::send(
            State(self.s.clone()),
            Path(chat.to_owned()),
            phone.then_some(axum::Extension(idle::FromPhone)),
            Json(serde_json::from_value(body).unwrap()),
        );
        let answer = sent.await.map_err(|e| e.0).unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
        id
    }
    /// Waits until nobody has the word in the main chat any more.
    pub async fn idle(&self) {
        until("the person's turn to end", || {
            self.s.briefing.conversation.idle().is_some()
        })
        .await;
    }
    pub async fn view(&self, chat: &str) -> Value {
        let view = super::super::detail(State(self.s.clone()), Path(chat.to_owned()));
        view.await.map_err(|e| e.0).unwrap().0
    }
    pub async fn rows(&self) -> Vec<Value> {
        let rows = super::super::list(State(self.s.clone())).await;
        rows.map_err(|e| e.0).unwrap().0.as_array().unwrap().clone()
    }

    /// The payloads of every request with this tag the engine got, over all restarts.
    pub fn requests(&self, tag: &str) -> Vec<Value> {
        let log = std::fs::read_to_string(self.dir.path().join("engine-requests.jsonl"));
        let log = log.unwrap_or_default();
        let rows = log
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap());
        rows.filter(|r| r["tag"] == tag)
            .map(|r| r["payload"].clone())
            .collect()
    }
    pub fn commands(&self, kind: &str) -> Vec<Value> {
        let mut rows = self.requests("orchestration.dispatchCommand");
        rows.retain(|r| r["type"] == kind);
        rows
    }
    /// The prompts with which Arca wrote messages of its own, by either way.
    pub fn prompts(&self) -> Vec<String> {
        let calls = self.requests("orchestration.toollessTurn");
        let sent = self.commands("message.dispatch");
        let texts = calls.iter().chain(&sent).filter_map(|r| r["text"].as_str());
        texts
            .filter(|t| t.starts_with("You are Arca, a colleague of"))
            .map(str::to_owned)
            .collect()
    }
    /// Waits until the engine has a run going for the message with this text. Its log of requests
    /// names the message a moment earlier, when a restart would still lose it.
    pub async fn begun(&self, text: &str) {
        let rows = |entry: &Value, key: &str| entry[key].as_array().cloned().unwrap_or_default();
        until("the engine to begin with it", || {
            let state = std::fs::read(self.dir.path().join("engine-state.json"));
            let state: Value =
                serde_json::from_slice(&state.unwrap_or_default()).unwrap_or_default();
            let mut threads = state["threads"].as_object().into_iter().flatten();
            threads.any(|(_, entry)| {
                let runs = rows(entry, "runs");
                rows(entry, "messages").iter().any(|m| {
                    m["text"].as_str().is_some_and(|said| said.contains(text))
                        && runs
                            .iter()
                            .any(|r| r["userMessageId"] == m["id"] && r["status"] == "running")
                })
            })
        })
        .await;
    }
    pub fn touch(&self, name: &str) {
        std::fs::write(self.dir.path().join(name), "").unwrap();
    }

    /// The daemon and its engine die and start again on the same profile.
    pub async fn restart(mut self) -> Self {
        self.s.engine_child.close();
        self.s.engine_child.stop().await.unwrap();
        self.s.briefing.detach();
        self.s = service(self.dir.path(), &self.clock, &self.told, &self.sources);
        super::catch_up(&self.s).await;
        self
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.s.briefing.detach();
    }
}

pub(super) async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..3_000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("waited too long for {what}");
}

/// A local time on a day in December 2026, in Seoul.
pub(super) fn seoul(day: i8, hour: i8, minute: i8) -> i64 {
    let zone = schedule::zone("Asia/Seoul").unwrap();
    let time = jiff::civil::Time::constant(hour, minute, 0, 0);
    let date = jiff::civil::Date::constant(2026, 12, day);
    let at = schedule::at_local(date, time, &zone).unwrap();
    at.timestamp().as_millisecond()
}
