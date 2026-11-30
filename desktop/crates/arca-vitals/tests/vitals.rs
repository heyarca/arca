use std::time::Duration;

use arca_vitals::{VitalsClient, VitalsError};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

const TOKEN: &str = "d1.unit-test.synthetic-signature";
const TODAY_PATH: &str = "/api/arca/vitals/today";
const WEEK_PATH: &str = "/api/arca/vitals/week";
const TODAY_FIXTURE: &str = include_str!("fixtures/today.json");
const WEEK_FIXTURE: &str = include_str!("fixtures/week.json");

fn loopback_client(server: &MockServer) -> VitalsClient {
    VitalsClient::new(&server.uri(), TOKEN).expect("loopback client")
}

fn short_timeout_client(server: &MockServer) -> VitalsClient {
    let transport =
        arca_core::transport::ReqwestTransport::with_timeout(Duration::from_millis(150))
            .expect("transport");
    VitalsClient::with_transport(&server.uri(), TOKEN, transport).expect("client")
}

#[tokio::test]
async fn today_returns_the_typed_payload_from_a_loopback_server() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .and(header("accept", "application/json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(TODAY_FIXTURE))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    let today = client.today().await.expect("today payload");

    assert_eq!(today.day.as_deref(), Some("2026-11-30"));
    assert_eq!(today.scores.readiness, Some(72));
    assert_eq!(today.scores.stress, Some(30));
    assert_eq!(
        today.sleep.as_ref().map(|sleep| sleep.asleep_minutes),
        Some(430)
    );
    assert_eq!(today.focus_windows.len(), 2);
    assert_eq!(today.meals[0].label, "Bibimbap");
    assert_eq!(today.calories.burned_calories, Some(310.0));
    assert_eq!(today.deep_measures[0].focus_depth, 71);
    assert_eq!(
        today.phone.as_ref().and_then(|phone| phone.phone_seen),
        Some(true)
    );

    let requests = server.received_requests().await.expect("captured requests");
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method.as_str(), "GET");
    assert!(request.url.path().ends_with(TODAY_PATH));
    assert_eq!(
        request
            .headers
            .get("authorization")
            .and_then(|value| value.to_str().ok()),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    server.verify().await;
}

#[tokio::test]
async fn week_returns_ledger_coach_and_days() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(WEEK_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string(WEEK_FIXTURE))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    let week = client.week().await.expect("week payload");

    assert_eq!(week.week_of.as_deref(), Some("2026-11-23"));
    let ledger = week.ledger.expect("ledger");
    assert!(ledger.has_content());
    assert_eq!(ledger.absorbed, 4);
    let coach = week.coach.expect("coach");
    assert_eq!(coach.headline, "Sleep is your lever this week");
    assert_eq!(week.days.len(), 2);
    assert_eq!(week.days[1].readiness, Some(72));
    server.verify().await;
}

#[tokio::test]
async fn a_not_found_response_means_health_unavailable() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::HealthUnavailable));
    server.verify().await;
}

#[tokio::test]
async fn an_empty_today_response_means_health_unavailable() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::HealthUnavailable));
    server.verify().await;
}

#[tokio::test]
async fn a_phone_link_alone_is_not_health_data() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"day":"2026-11-30","phone":{"phoneSeen":true}}"#),
        )
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::HealthUnavailable));
    server.verify().await;
}

#[tokio::test]
async fn an_empty_week_response_means_health_unavailable() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(WEEK_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"ledger":{"zoneMinutes":0,"absorbed":0,"escalated":0,"loopsClosed":0}}"#,
        ))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    assert_eq!(client.week().await, Err(VitalsError::HealthUnavailable));
    server.verify().await;
}

#[tokio::test]
async fn an_unauthorized_device_token_maps_to_401() {
    let server = MockServer::start().await;
    for target in [TODAY_PATH, WEEK_PATH] {
        Mock::given(method("GET"))
            .and(path(target))
            .respond_with(ResponseTemplate::new(401))
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = loopback_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::Unauthorized));
    assert_eq!(client.week().await, Err(VitalsError::Unauthorized));
    server.verify().await;
}

#[tokio::test]
async fn rate_limiting_carries_the_retry_after_hint() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "30")
                .set_body_string(r#"{"error":"rate_limited"}"#),
        )
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);
    assert_eq!(
        client.today().await,
        Err(VitalsError::RateLimited {
            retry_after_seconds: Some(30)
        })
    );

    Mock::given(method("GET"))
        .and(path(WEEK_PATH))
        .respond_with(ResponseTemplate::new(429))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(
        client.week().await,
        Err(VitalsError::RateLimited {
            retry_after_seconds: None
        })
    );
    server.verify().await;
}

#[tokio::test]
async fn a_slow_body_times_out_instead_of_hanging() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(TODAY_FIXTURE)
                .set_delay(Duration::from_secs(2)),
        )
        .mount(&server)
        .await;
    let client = short_timeout_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::Timeout));
}

#[tokio::test]
async fn a_refused_connection_is_a_network_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let addr = listener.local_addr().expect("address");
    drop(listener);
    let client = VitalsClient::new(&format!("http://{addr}"), TOKEN).expect("client");

    assert_eq!(client.today().await, Err(VitalsError::Network));
}

#[tokio::test]
async fn a_broken_body_is_an_invalid_response() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::InvalidResponse));
    server.verify().await;
}

#[tokio::test]
async fn a_body_over_the_limit_is_refused_without_buffering() {
    let server = MockServer::start().await;
    let oversized = "x".repeat(1024 * 1024 + 1);
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string(oversized))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::ResponseTooLarge));
    server.verify().await;
}

#[tokio::test]
async fn server_errors_keep_the_status_code() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(TODAY_PATH))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;
    let client = loopback_client(&server);

    assert_eq!(client.today().await, Err(VitalsError::Http { status: 503 }));
    server.verify().await;
}

#[tokio::test]
async fn a_malformed_token_is_rejected_before_connecting() {
    let server = MockServer::start().await;

    assert!(matches!(
        VitalsClient::new(&server.uri(), "   "),
        Err(VitalsError::InvalidCredential)
    ));
    assert!(
        server
            .received_requests()
            .await
            .expect("captured")
            .is_empty()
    );
}

#[test]
fn non_arca_origins_are_refused_before_any_request() {
    for origin in [
        "http://vitals.example.com",
        "https://user:secret@arca.test",
        "https://arca.test/api/arca/vitals/today",
    ] {
        assert!(
            matches!(
                VitalsClient::new(origin, TOKEN),
                Err(VitalsError::InvalidOrigin)
            ),
            "{origin}"
        );
    }
}

#[test]
fn error_shapes_serialize_for_ipc() {
    let rate_limited = serde_json::to_value(VitalsError::RateLimited {
        retry_after_seconds: Some(30),
    })
    .unwrap();
    assert_eq!(
        rate_limited,
        serde_json::json!({"kind": "rateLimited", "retryAfterSeconds": 30})
    );
    let unavailable = serde_json::to_value(VitalsError::HealthUnavailable).unwrap();
    assert_eq!(
        unavailable,
        serde_json::json!({"kind": "healthUnavailable"})
    );
}
