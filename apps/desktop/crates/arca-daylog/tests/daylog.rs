use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde_json::json;
use tempfile::tempdir;
use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

use arca_core::transport::{HeaderMap, HttpResponse, InProcessTransport, StatusCode};
use arca_daylog::{
    ANTHROPIC_MESSAGES_PATH, ANTHROPIC_VERSION, ActivityTracker, DEFAULT_DIGEST_MODEL,
    DIGEST_PROMPT, DayDigestGenerator, DayLogAppSummary, DayLogError, DayLogState, DayLogStore,
    DayLogTimelineEntry, FrontmostApp, FrontmostSource, SystemTimeContext, TimeContext,
    compressed_story, day_for_apple_seconds, day_string, folder_date, should_append, summaries,
    system_time_to_apple_seconds, timeline_markdown, unix_to_apple_seconds,
};

const KST: UtcOffset = match UtcOffset::from_hms(9, 0, 0) {
    Ok(offset) => offset,
    Err(_) => panic!("KST is a valid offset"),
};

fn utc(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> f64 {
    let date = Date::from_calendar_date(year, Month::try_from(month).unwrap(), day).unwrap();
    let time = Time::from_hms(hour, minute, 0).unwrap();
    unix_to_apple_seconds(
        PrimitiveDateTime::new(date, time)
            .assume_utc()
            .unix_timestamp() as f64,
    )
}

fn entry(timestamp: f64, bundle_id: &str, app_name: &str) -> DayLogTimelineEntry {
    DayLogTimelineEntry::new(timestamp, bundle_id, app_name)
}

#[test]
fn timeline_roundtrip_keeps_the_swift_json_shape() {
    let dir = tempdir().unwrap();
    let store = DayLogStore::new(dir.path());
    let day = folder_date("2026-11-30").unwrap();

    store
        .append_on(day, &entry(817_554_630.5, "com.apple.Safari", "사파리"))
        .unwrap();
    let line = fs::read_to_string(store.timeline_path(day)).unwrap();
    assert_eq!(
        line,
        "{\"timestamp\":817554630.5,\"bundleId\":\"com.apple.Safari\",\"appName\":\"사파리\"}\n"
    );

    let entries = store.read_date(day).unwrap();
    assert_eq!(
        entries,
        vec![entry(817_554_630.5, "com.apple.Safari", "사파리")]
    );
}

#[test]
fn read_date_parses_swift_written_files_and_skips_garbage() {
    let dir = tempdir().unwrap();
    let store = DayLogStore::new(dir.path());
    let day = folder_date("2026-11-30").unwrap();
    let path = store.timeline_path(day);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "{\"timestamp\":817554630.5,\"bundleId\":\"com.apple.Safari\",\"appName\":\"Safari\"}\n\
         {not json at all}\n\
         {\"timestamp\":817554660,\"bundleId\":\"com.apple.Xcode\",\"appName\":\"Xcode\"}\n",
    )
    .unwrap();

    let entries = store.read_date(day).unwrap();
    assert_eq!(
        entries,
        vec![
            entry(817_554_630.5, "com.apple.Safari", "Safari"),
            entry(817_554_660.0, "com.apple.Xcode", "Xcode"),
        ]
    );

    // A day with no file is an empty day, not an error.
    let empty = folder_date("2026-11-29").unwrap();
    assert!(store.read_date(empty).unwrap().is_empty());
}

#[test]
fn append_uses_the_local_calendar_day_for_the_folder() {
    let dir = tempdir().unwrap();
    let store = DayLogStore::new(dir.path());
    // 2026-11-30T14:30Z == 23:30 KST on Nov 30; one hour later it is Dec 1.
    let late_evening = utc(2026, 11, 30, 14, 30);
    let just_past_midnight = late_evening + 3_600.0;

    let first = store
        .append(&entry(late_evening, "com.apple.Safari", "Safari"), KST)
        .unwrap();
    assert_eq!(first.parent().unwrap().file_name().unwrap(), "2026-11-30");
    let second = store
        .append(&entry(just_past_midnight, "com.apple.Notes", "Notes"), KST)
        .unwrap();
    assert_eq!(second.parent().unwrap().file_name().unwrap(), "2026-12-01");

    assert_eq!(
        store
            .read_date(folder_date("2026-11-30").unwrap())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store
            .read_date(folder_date("2026-12-01").unwrap())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn summaries_aggregate_two_apps_with_overlapping_timestamps() {
    let entries = vec![
        entry(0.0, "com.apple.Safari", "Safari"),
        entry(300.0, "com.apple.Xcode", "Xcode"),
        entry(600.0, "com.apple.Safari", "Safari"),
        entry(900.0, "com.apple.Notes", "Notes"),
    ];
    let until = 1_500.0;

    // The same entries in file order and reversed must agree.
    let mut shuffled = entries.clone();
    shuffled.reverse();
    for input in [&entries, &shuffled] {
        let out = summaries(input, until);
        assert_eq!(
            out,
            vec![
                // Notes covers 900 -> 1500 = 600 s.
                DayLogAppSummary {
                    bundle_id: "com.apple.Notes".to_owned(),
                    app_name: "Notes".to_owned(),
                    seconds: 600.0,
                    last_active_at: 900.0,
                },
                // Safari covers 0 -> 300 and 600 -> 900 = 600 s; the seconds
                // tie breaks to Safari before Xcode by name.
                DayLogAppSummary {
                    bundle_id: "com.apple.Safari".to_owned(),
                    app_name: "Safari".to_owned(),
                    seconds: 600.0,
                    last_active_at: 600.0,
                },
                DayLogAppSummary {
                    bundle_id: "com.apple.Xcode".to_owned(),
                    app_name: "Xcode".to_owned(),
                    seconds: 300.0,
                    last_active_at: 300.0,
                },
            ]
        );
    }
}

#[test]
fn summaries_cap_the_final_segment_at_thirty_minutes() {
    let entries = vec![entry(0.0, "com.apple.Safari", "Safari")];
    let out = summaries(&entries, 45.0 * 60.0);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].seconds, 30.0 * 60.0);
    assert_eq!(out[0].minutes(), 30);
}

#[test]
fn summaries_follow_the_last_app_name_and_round_minutes_up() {
    // 90 s of Safari, then the app renames: minutes round 1.5 up to 2.
    let entries = vec![
        entry(0.0, "com.apple.Safari", "Safari"),
        entry(90.0, "com.apple.Safari", "Safari Tech Talk"),
    ];
    let out = summaries(&entries, 90.0);
    assert_eq!(out[0].app_name, "Safari Tech Talk");
    assert_eq!(out[0].minutes(), 2);
    assert_eq!(out[0].last_active_at, 90.0);

    let tiny = summaries(&[entry(0.0, "id", "Tiny")], 1.0);
    assert_eq!(tiny[0].minutes(), 1);
}

#[test]
fn should_append_debounces_by_bundle_id() {
    let first = entry(0.0, "com.apple.Safari", "Safari");
    let same = entry(300.0, "com.apple.Safari", "Safari");
    let other = entry(600.0, "com.apple.Xcode", "Xcode");
    assert!(should_append(None, &first));
    assert!(!should_append(Some(&first), &same));
    assert!(should_append(Some(&first), &other));
}

#[test]
fn compressed_story_renders_the_switch_chain() {
    let start = utc(2026, 11, 30, 0, 0); // 09:00 KST
    let entries = vec![
        entry(start, "com.apple.Safari", "Safari"),
        entry(start + 90.0, "com.apple.Xcode", "Xcode"),
    ];
    assert_eq!(
        compressed_story(&entries, 30, KST),
        "09:00 Safari -> 09:01 Xcode"
    );
    assert_eq!(compressed_story(&entries, 1, KST), "09:00 Safari");
    assert_eq!(compressed_story(&[], 30, KST), "타임라인 없음");
}

#[test]
fn timeline_markdown_matches_the_swift_format() {
    let start = utc(2026, 11, 30, 0, 0);
    let entries = vec![
        entry(start, "com.apple.Safari", "Safari"),
        entry(start + 90.0, "com.apple.Xcode", "Xcode"),
    ];
    let markdown = timeline_markdown(&entries, start + 1_800.0, KST, &["회의 A".to_owned()], &[]);
    // Xcode: 1710 s -> 29 min. Safari: 90 s -> 2 min.
    let expected = "# 오늘의 로컬 타임라인\n\n\
         ## 앱별 사용 시간\n\
         - Xcode: 29분\n\
         - Safari: 2분\n\n\
         ## 앱 전환 흐름\n\
         09:00 Safari -> 09:01 Xcode\n\n\
         ## 오늘의 회의/세션\n\
         - 회의 A\n\n\
         ## 오늘 생성/완료한 Todo\n\
         - 없음";
    assert_eq!(markdown, expected);
}

#[test]
fn day_folders_roundtrip_and_reject_garbage() {
    let day = Date::from_calendar_date(2026, Month::November, 30).unwrap();
    assert_eq!(day_string(day), "2026-11-30");
    assert_eq!(folder_date("2026-11-30"), Some(day));
    assert_eq!(folder_date("not-a-day"), None);
    assert_eq!(folder_date("2026-13-40"), None);
    assert_eq!(folder_date("2026-11-30-backup"), None);
}

#[test]
fn cleanup_old_days_removes_folders_older_than_fourteen_days() {
    let dir = tempdir().unwrap();
    let store = DayLogStore::new(dir.path());
    for name in ["2026-11-01", "2026-11-16", "2026-11-20", "2026-11-30"] {
        fs::create_dir_all(dir.path().join("daylog").join(name)).unwrap();
    }
    fs::write(dir.path().join("daylog").join("notes.txt"), "keep").unwrap();

    let today = folder_date("2026-11-30").unwrap();
    let removed = store.cleanup_old_days(today, 14).unwrap();
    assert_eq!(
        removed,
        vec!["2026-11-01".to_owned(), "2026-11-16".to_owned()]
    );
    assert!(dir.path().join("daylog").join("2026-11-20").exists());
    assert!(dir.path().join("daylog").join("2026-11-30").exists());
    assert!(dir.path().join("daylog").join("notes.txt").exists());
}

fn digest_response_body() -> serde_json::Value {
    json!({
        "id": "msg_1",
        "type": "message",
        "role": "assistant",
        "model": "claude-sonnet-5",
        "content": [{
            "type": "tool_use",
            "id": "toolu_1",
            "name": "write_day_digest",
            "input": {
                "titleSuffix": "오늘의 흐름",
                "summaryMarkdown": "## 오늘 한 일\n- 브라우저로 자료 조사",
                "unfinished": ["회신 대기"],
                "progress": ["메모 정리 중"]
            }
        }],
        "stop_reason": "tool_use"
    })
}

#[tokio::test]
async fn digest_generator_parses_the_forced_tool_response() {
    let captured = Arc::new(Mutex::new(None::<(String, String)>));
    let generator = DayDigestGenerator::with_transport(
        "https://api.anthropic.com",
        InProcessTransport::new({
            let captured = Arc::clone(&captured);
            move |request| {
                *captured.lock().unwrap() =
                    Some((request.method.to_string(), request.url.to_string()));
                Ok(HttpResponse {
                    status: StatusCode::OK,
                    headers: HeaderMap::new(),
                    body: serde_json::to_vec(&digest_response_body()).unwrap(),
                })
            }
        }),
    )
    .unwrap();

    let digest = generator
        .generate("test-key", DEFAULT_DIGEST_MODEL, "타임라인")
        .await
        .unwrap();
    assert_eq!(digest.title_suffix, "오늘의 흐름");
    assert_eq!(
        digest.summary_markdown,
        "## 오늘 한 일\n- 브라우저로 자료 조사"
    );
    assert_eq!(digest.unfinished, vec!["회신 대기"]);
    assert_eq!(digest.progress, vec!["메모 정리 중"]);
    assert!(
        digest
            .full_markdown()
            .contains("## 진행 메모\n- 메모 정리 중")
    );
    assert!(
        digest
            .full_markdown()
            .contains("## 미완료/확인 필요\n- 회신 대기")
    );

    let (method, url) = captured.lock().unwrap().clone().unwrap();
    assert_eq!(method, "POST");
    assert_eq!(url, "https://api.anthropic.com/v1/messages");
}

#[tokio::test]
async fn digest_generator_reports_api_and_parse_failures() {
    let server_error = DayDigestGenerator::with_transport(
        "https://api.anthropic.com",
        InProcessTransport::new(|_| {
            Ok(HttpResponse {
                status: StatusCode::INTERNAL_SERVER_ERROR,
                headers: HeaderMap::new(),
                body: b"boom".to_vec(),
            })
        }),
    )
    .unwrap()
    .generate("test-key", DEFAULT_DIGEST_MODEL, "타임라인")
    .await
    .unwrap_err();
    assert!(matches!(
        server_error,
        DayLogError::Api { status: 500, ref message } if message == "boom"
    ));

    let no_tool_use = DayDigestGenerator::with_transport(
        "https://api.anthropic.com",
        InProcessTransport::new(|_| {
            Ok(HttpResponse {
                status: StatusCode::OK,
                headers: HeaderMap::new(),
                body: br#"{"content":[{"type":"text","text":"no tool"}]}"#.to_vec(),
            })
        }),
    )
    .unwrap()
    .generate("test-key", DEFAULT_DIGEST_MODEL, "타임라인")
    .await
    .unwrap_err();
    assert!(matches!(no_tool_use, DayLogError::InvalidResponse));
}

#[tokio::test]
async fn digest_generator_rejects_invalid_origins_and_keys() {
    let plain_http = DayDigestGenerator::with_transport(
        "http://api.anthropic.com",
        InProcessTransport::new(|_| unreachable!("no request should be sent")),
    );
    assert!(matches!(
        plain_http.unwrap_err(),
        DayLogError::InvalidOrigin
    ));

    let with_credentials = DayDigestGenerator::with_transport(
        "https://user:pass@api.anthropic.com",
        InProcessTransport::new(|_| unreachable!("no request should be sent")),
    );
    assert!(matches!(
        with_credentials.unwrap_err(),
        DayLogError::InvalidOrigin
    ));

    let generator = DayDigestGenerator::with_transport(
        "https://api.anthropic.com",
        InProcessTransport::new(|_| unreachable!("the key check fails first")),
    )
    .unwrap();
    // HeaderValue accepts non-ASCII (obs-text) but rejects control bytes.
    let error = generator
        .generate("bad\u{0}key", DEFAULT_DIGEST_MODEL, "타임라인")
        .await
        .unwrap_err();
    assert!(matches!(error, DayLogError::InvalidApiKey));
}

#[tokio::test]
async fn digest_mock_http_receives_the_swift_request_and_truncates_the_timeline() {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(digest_response_body()))
        .mount(&server)
        .await;
    let generator = DayDigestGenerator::new(&server.uri()).unwrap();

    let long_timeline = "a".repeat(15_000);
    let digest = generator
        .generate("test-key-digest", "claude-haiku-test", &long_timeline)
        .await
        .unwrap();
    assert_eq!(digest.title_suffix, "오늘의 흐름");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.url.path(), ANTHROPIC_MESSAGES_PATH);
    assert_eq!(
        request
            .headers
            .get("x-api-key")
            .and_then(|value| value.to_str().ok()),
        Some("test-key-digest")
    );
    assert_eq!(
        request
            .headers
            .get("anthropic-version")
            .and_then(|value| value.to_str().ok()),
        Some(ANTHROPIC_VERSION)
    );
    let body = request.body_json::<serde_json::Value>().unwrap();
    assert_eq!(body["model"], "claude-haiku-test");
    assert_eq!(body["max_tokens"], 2400);
    assert_eq!(
        body["tool_choice"],
        json!({"type": "tool", "name": "write_day_digest"})
    );
    assert_eq!(body["tools"][0]["name"], "write_day_digest");
    assert_eq!(
        body["tools"][0]["input_schema"]["required"],
        json!(["titleSuffix", "summaryMarkdown", "unfinished", "progress"])
    );
    let prompt = body["messages"][0]["content"][0]["text"].as_str().unwrap();
    assert!(prompt.starts_with("너는 ARCA."));
    assert_eq!(
        prompt.chars().count(),
        DIGEST_PROMPT.chars().count() + 2 + 12_000
    );
    assert!(prompt.ends_with('a'));
}

fn fixture_app(bundle_id: &str) -> Option<FrontmostApp> {
    Some(FrontmostApp {
        bundle_id: bundle_id.to_owned(),
        app_name: bundle_id.to_owned(),
    })
}

/// Replays a scripted frontmost sequence, then repeats the final value so the
/// polling thread stays deterministic however often it ticks.
struct FixtureSource(Mutex<Vec<FrontmostApp>>);

impl FixtureSource {
    fn new(sequence: Vec<Option<FrontmostApp>>) -> Self {
        Self(Mutex::new(sequence.into_iter().flatten().collect()))
    }
}

impl FrontmostSource for FixtureSource {
    fn frontmost(&self) -> Option<FrontmostApp> {
        let mut queue = self.0.lock().unwrap();
        let current = queue.first().cloned();
        if queue.len() > 1 {
            queue.remove(0);
        }
        current
    }
}

/// Fixed KST; each `now_apple_seconds` call advances by 30 seconds.
struct FixtureTime {
    seconds: Mutex<f64>,
}

impl FixtureTime {
    fn new() -> Self {
        Self {
            seconds: Mutex::new(0.0),
        }
    }
}

impl TimeContext for FixtureTime {
    fn now_apple_seconds(&self) -> f64 {
        // 30 s steps keep every call inside the epoch day (2001-01-01 in KST).
        let mut seconds = self.seconds.lock().unwrap();
        *seconds += 30.0;
        *seconds
    }

    fn local_offset(&self) -> Result<UtcOffset, DayLogError> {
        Ok(KST)
    }
}

#[test]
fn tracker_commands_start_stop_and_report_status() {
    let dir = tempdir().unwrap();
    let state = DayLogState::new(dir.path());
    assert_eq!(
        arca_daylog::daylog_status(&state),
        arca_daylog::DayLogStatus {
            tracking: false,
            last_error: None
        }
    );

    let time: Arc<dyn TimeContext> = Arc::new(FixtureTime::new());
    let tracker = ActivityTracker::new(
        Arc::new(FixtureSource::new(vec![fixture_app("a"), fixture_app("b")])),
        Arc::clone(&time),
        Arc::clone(state.store()),
    )
    .with_interval(Duration::from_millis(1));
    arca_daylog::daylog_start_tracking_with(&state, tracker).unwrap();
    assert!(arca_daylog::daylog_status(&state).tracking);
    assert!(matches!(
        arca_daylog::daylog_start_tracking_with(
            &state,
            ActivityTracker::new(
                Arc::new(FixtureSource::new(vec![fixture_app("a")])),
                Arc::new(FixtureTime::new()),
                Arc::clone(state.store()),
            )
            .with_interval(Duration::from_millis(1)),
        ),
        Err(DayLogError::AlreadyTracking)
    ));

    std::thread::sleep(Duration::from_millis(120));
    assert!(arca_daylog::daylog_stop_tracking(&state).unwrap());
    assert!(!arca_daylog::daylog_status(&state).tracking);
    assert!(!arca_daylog::daylog_stop_tracking(&state).unwrap());

    // The poll recorded a then b, once each, with increasing timestamps. The
    // fixture clock advanced at least three steps (seed plus two polls).
    let day = folder_date("2001-01-01").unwrap();
    let entries = state.store().read_date(day).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].bundle_id, "a");
    assert_eq!(entries[1].bundle_id, "b");
    assert!(entries[1].timestamp > entries[0].timestamp);
}

#[test]
fn daylog_read_date_parses_dates_and_defaults_to_today() {
    let dir = tempdir().unwrap();
    let state = DayLogState::new(dir.path());

    let error = arca_daylog::daylog_read_date(&state, Some("not-a-day")).unwrap_err();
    assert!(matches!(
        error,
        DayLogError::InvalidDate { ref input } if input == "not-a-day"
    ));

    // A past day that cannot collide with the machine's today.
    let day = folder_date("2025-01-15").unwrap();
    state
        .store()
        .append_on(day, &entry(1.0, "id", "Pinned"))
        .unwrap();
    let pinned = arca_daylog::daylog_read_date(&state, Some("2025-01-15")).unwrap();
    assert_eq!(pinned, vec![entry(1.0, "id", "Pinned")]);
    assert!(
        arca_daylog::daylog_read_date(&state, Some("2025-01-14"))
            .unwrap()
            .is_empty()
    );

    // Today is whatever this machine's local day is; an entry written with the
    // same context must come back through the None default.
    let time = SystemTimeContext;
    let now_apple = system_time_to_apple_seconds(SystemTime::now());
    let offset = time.local_offset().unwrap();
    let today = day_for_apple_seconds(now_apple, offset).unwrap();
    state
        .store()
        .append_on(today, &entry(now_apple, "id", "Today"))
        .unwrap();
    let read_today = arca_daylog::daylog_read_date(&state, None).unwrap();
    assert_eq!(read_today, vec![entry(now_apple, "id", "Today")]);
}

#[tokio::test]
async fn daylog_generate_digest_uses_todays_timeline() {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(digest_response_body()))
        .mount(&server)
        .await;
    let dir = tempdir().unwrap();
    let state = DayLogState::with_generator_origin(dir.path(), &server.uri());

    let time = SystemTimeContext;
    let now_apple = time.now_apple_seconds();
    let offset = time.local_offset().unwrap();
    let today = day_for_apple_seconds(now_apple, offset).unwrap();
    state
        .store()
        .append_on(
            today,
            &entry(now_apple, "com.apple.DayLogTest", "DayLogTest"),
        )
        .unwrap();

    let digest = arca_daylog::daylog_generate_digest(&state, "test-key", None)
        .await
        .unwrap();
    assert_eq!(digest.title_suffix, "오늘의 흐름");

    let requests = server.received_requests().await.unwrap();
    let body = requests[0].body_json::<serde_json::Value>().unwrap();
    assert_eq!(body["model"], DEFAULT_DIGEST_MODEL);
    let prompt = body["messages"][0]["content"][0]["text"].as_str().unwrap();
    assert!(prompt.contains("오늘의 로컬 타임라인"));
    assert!(prompt.contains("- DayLogTest: "));
    // The timeline prompt keeps at most 12_000 characters.
    assert!(prompt.chars().count() <= DIGEST_PROMPT.chars().count() + 2 + 12_000);
}
